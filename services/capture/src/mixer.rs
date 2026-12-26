//! Sound from several devices, each with its own clock, as one that fits to the pictures.

use std::collections::VecDeque;

use crate::mkv::RATE;

/// How much may wait before some is left out, in moments. The clocks of devices differ by a few
/// seconds in a day.
const MOST: usize = RATE as usize / 2;

/// How much waits after that
const LEFT: usize = RATE as usize / 20;

struct Source {
    rate: f64,
    /// Each moment has a left and a right one.
    queue: VecDeque<[f32; 2]>,
    /// The last one that came
    last: [f32; 2],
    /// Where the next one is that is needed, between the last one and those that come
    at: f64,
}

pub struct Mixer {
    sources: Vec<Source>,
    /// How many moments were taken
    pub taken: u64,
}

impl Mixer {
    /// One source for each of these rates
    pub fn new(rates: &[u32]) -> Self {
        let source = |rate: &u32| Source {
            rate: f64::from((*rate).max(1)),
            queue: VecDeque::new(),
            last: [0.0; 2],
            at: 0.0,
        };
        Self {
            sources: rates.iter().map(source).collect(),
            taken: 0,
        }
    }

    /// What was heard, with two channels
    pub fn push(&mut self, source: usize, samples: &[f32]) {
        let Some(source) = self.sources.get_mut(source) else {
            return;
        };
        let step = source.rate / f64::from(RATE);
        for next in samples.as_chunks::<2>().0 {
            while source.at < 1.0 {
                let between = |i: usize| {
                    let (a, b) = (source.last[i], next[i]);
                    a + (b - a) * source.at as f32
                };
                source.queue.push_back([between(0), between(1)]);
                source.at += step;
            }
            source.at -= 1.0;
            source.last = *next;
        }
        if source.queue.len() > MOST {
            source.queue.drain(..source.queue.len() - LEFT);
        }
    }

    /// Everything up to this moment. Where nothing was heard, it is silent.
    pub fn take(&mut self, until: u64) -> Vec<u8> {
        let count = until.saturating_sub(self.taken) as usize;
        let mut mixed = vec![[0.0_f32; 2]; count];
        for source in &mut self.sources {
            let there = source.queue.len().min(count);
            for (sum, [left, right]) in mixed.iter_mut().zip(source.queue.drain(..there)) {
                sum[0] += left;
                sum[1] += right;
            }
        }
        self.taken += count as u64;
        let samples = mixed.iter().flatten();
        let samples = samples.map(|s| (s.clamp(-1.0, 1.0) * f32::from(i16::MAX)).round() as i16);
        samples.flat_map(i16::to_le_bytes).collect()
    }

    /// What was heard while it paused doesn't belong to it.
    pub fn clear(&mut self) {
        self.sources.iter_mut().for_each(|s| s.queue.clear());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(data: &[u8]) -> Vec<i16> {
        let samples = data.as_chunks::<2>().0.iter();
        samples.map(|b| i16::from_le_bytes(*b)).collect()
    }

    #[test]
    fn sums_and_silence() {
        let mut mixer = Mixer::new(&[RATE, RATE]);
        // The first moment is between silence and what comes first.
        mixer.push(0, &[0.5, 0.0, 0.5, 0.0, 0.5, 0.0]);
        mixer.push(1, &[0.75, 0.25, 0.75, 0.25]);
        let out = read(&mixer.take(4));
        assert_eq!(out.len(), 8);
        assert_eq!(out[..2], [0, 0]);
        assert_eq!(out[2..4], [i16::MAX, 8192], "not more than the loudest");
        assert_eq!(out[4..6], [16384, 0]);
        assert_eq!(out[6..], [0, 0], "nothing was heard");
        assert_eq!(mixer.taken, 4);
        assert!(mixer.take(3).is_empty());
    }

    #[test]
    fn other_rates() {
        let mut mixer = Mixer::new(&[RATE / 2]);
        mixer.push(0, &[1.0; 2 * 100]);
        assert_eq!(mixer.sources[0].queue.len(), 200);
        let mut mixer = Mixer::new(&[RATE * 2]);
        mixer.push(0, &[1.0; 2 * 100]);
        assert_eq!(mixer.sources[0].queue.len(), 50);
    }

    #[test]
    fn it_doesnt_fall_behind() {
        let mut mixer = Mixer::new(&[RATE]);
        mixer.push(0, &vec![0.1; 2 * RATE as usize]);
        assert_eq!(mixer.sources[0].queue.len(), LEFT);
        mixer.clear();
        assert_eq!(read(&mixer.take(1)), [0, 0]);
    }
}
