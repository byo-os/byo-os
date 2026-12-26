//! How loud a recording is, as one sees it, and where in it someone points.

/// What is less loud than this looks like silence, in decibels.
const QUIET: f32 = -54.0;

/// How high a bar is for a peak, both from 0 to 1. It follows decibels, as ears do. Otherwise
/// speech would be a flat line with a few spikes.
pub fn height(peak: f32) -> f32 {
    if peak <= 0.0 {
        return 0.0;
    }
    let decibels = 20.0 * peak.min(1.0).log10();
    (1.0 - decibels / QUIET).clamp(0.0, 1.0)
}

/// Finds the loudest sample of each part while more are heard.
pub struct Meter {
    /// How many samples there are in a part
    length: usize,
    peak: f32,
    count: usize,
}

impl Meter {
    /// Parts are as long as `rate / per_second` moments.
    pub fn new(rate: u32, channels: u16, per_second: u32) -> Self {
        let moments = (rate / per_second.max(1)).max(1) as usize;
        Self {
            length: moments * usize::from(channels.max(1)),
            peak: 0.0,
            count: 0,
        }
    }

    /// Returns the parts that are complete now.
    pub fn push(&mut self, samples: &[f32]) -> Vec<f32> {
        let mut done = Vec::new();
        for sample in samples {
            self.peak = self.peak.max(sample.abs());
            self.count += 1;
            if self.count == self.length {
                done.push(std::mem::take(&mut self.peak));
                self.count = 0;
            }
        }
        done
    }
}

/// The part of a recording that stays when the rest is cut off, in seconds
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Selection {
    pub start: f64,
    pub end: f64,
    pub length: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    Start,
    End,
}

impl Selection {
    /// What is left has to be at least this long.
    const LEAST: f64 = 0.1;

    pub fn all(length: f64) -> Self {
        Self {
            start: 0.0,
            end: length,
            length,
        }
    }

    pub fn is_all(&self) -> bool {
        self.start <= 0.0 && self.end >= self.length
    }

    /// Which end someone means who presses there
    pub fn closer(&self, at: f64) -> End {
        match (at - self.start).abs() <= (at - self.end).abs() {
            true => End::Start,
            false => End::End,
        }
    }

    pub fn set(&mut self, end: End, at: f64) {
        let least = Self::LEAST.min(self.length);
        match end {
            End::Start => self.start = at.min(self.end - least).max(0.0),
            End::End => self.end = at.max(self.start + least).min(self.length),
        }
    }
}

/// `1:02:03`, or `2:03` if it is short
pub fn time(seconds: f64) -> String {
    let all = seconds.max(0.0) as u64;
    let (hours, minutes, seconds) = (all / 3600, all / 60 % 60, all % 60);
    match hours {
        0 => format!("{minutes}:{seconds:02}"),
        _ => format!("{hours}:{minutes:02}:{seconds:02}"),
    }
}

/// With tenths, where someone chooses a moment
pub fn exact_time(seconds: f64) -> String {
    let tenths = (seconds.max(0.0) * 10.0).round() as u64;
    format!("{}.{}", time((tenths / 10) as f64), tenths % 10)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heights() {
        assert_eq!(height(0.0), 0.0);
        assert_eq!(height(1.0), 1.0);
        assert_eq!(height(9.0), 1.0);
        assert_eq!(height(0.0001), 0.0);
        let half = height(0.5);
        assert!((0.85..0.92).contains(&half), "{half}");
    }

    #[test]
    fn a_meter_doesnt_care_how_samples_come() {
        let samples: Vec<f32> = (0..100).map(|i| i as f32 / -100.0).collect();
        let mut whole = Meter::new(200, 1, 10);
        let all = whole.push(&samples);
        assert_eq!(all, [0.19, 0.39, 0.59, 0.79, 0.99]);
        let mut parts = Meter::new(200, 1, 10);
        let same: Vec<f32> = samples.chunks(7).flat_map(|c| parts.push(c)).collect();
        assert_eq!(same, all);
        assert_eq!(Meter::new(200, 2, 10).push(&samples).len(), 2);
    }

    #[test]
    fn what_is_left() {
        let mut part = Selection::all(10.0);
        assert!(part.is_all());
        assert_eq!(part.closer(3.0), End::Start);
        assert_eq!(part.closer(7.0), End::End);
        part.set(End::Start, 4.0);
        part.set(End::End, 99.0);
        assert_eq!((part.start, part.end), (4.0, 10.0));
        part.set(End::End, 1.0);
        assert!((part.end - 4.1).abs() < 1e-9);
        part.set(End::Start, -5.0);
        assert_eq!(part.start, 0.0);
        // Something very short can't be cut, but nothing breaks.
        let mut short = Selection::all(0.05);
        short.set(End::Start, 1.0);
        assert!(short.is_all());
    }

    #[test]
    fn times() {
        assert_eq!(time(0.9), "0:00");
        assert_eq!(time(125.0), "2:05");
        assert_eq!(time(3723.0), "1:02:03");
        assert_eq!(exact_time(59.96), "1:00.0");
        assert_eq!(exact_time(12.34), "0:12.3");
    }
}
