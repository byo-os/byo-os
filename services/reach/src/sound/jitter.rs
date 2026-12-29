//! How late packets of sound are. If the sound has gaps, more of it has to be kept ready.

use std::collections::VecDeque;

/// How much sound to keep ready, in milliseconds
const STEPS: [u32; 5] = [20, 60, 150, 200, 400];

/// More gaps than that in this time are too many.
const MOST_GAPS: usize = 3;
const WITHIN: u64 = 30_000;
/// What is late together is one gap.
const TOGETHER: u64 = 200;
/// After a pause, times don't fit together any more.
const PAUSE: u64 = 500;
/// How much faster or slower the clock of the other sound card may be
const DRIFT: f64 = 0.000_2;

const RATE: f64 = 48.0;
const LARGEST: usize = 1200;

/// What we need to know of a packet of RTP. Everything else isn't passed on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Packet {
    pub time: u32,
}

impl Packet {
    pub fn read(data: &[u8]) -> Option<Self> {
        if !(12..=LARGEST).contains(&data.len()) || data[0] >> 6 != 2 {
            return None;
        }
        let time = data.get(4..8)?.try_into().ok()?;
        Some(Self {
            time: u32::from_be_bytes(time),
        })
    }
}

/// How much to begin with
pub fn first(wanted: u32, is_far: bool) -> u32 {
    let wanted = wanted.max(if is_far { 150 } else { 0 });
    step_at(wanted)
}

fn step_at(least: u32) -> u32 {
    let found = STEPS.into_iter().find(|s| *s >= least);
    found.unwrap_or(STEPS[STEPS.len() - 1])
}

#[derive(Debug)]
pub struct Jitter {
    latency: u32,
    /// When the first packet came, and its time
    start: Option<(u64, u32)>,
    /// The shortest way that one took, compared to the first
    fastest: f64,
    last: u64,
    gaps: VecDeque<u64>,
}

impl Jitter {
    pub fn new(latency: u32) -> Self {
        Self {
            latency,
            start: None,
            fastest: 0.0,
            last: 0,
            gaps: VecDeque::new(),
        }
    }

    #[cfg(test)]
    pub fn latency(&self) -> u32 {
        self.latency
    }

    /// A packet has come. Returns how much to keep ready from now on, if that is more than before.
    pub fn add(&mut self, packet: Packet, now: u64) -> Option<u32> {
        let passed = now.saturating_sub(self.last);
        let (start, first) = match self.start {
            Some(start) if passed < PAUSE => start,
            _ => {
                self.start = Some((now, packet.time));
                self.fastest = 0.0;
                self.last = now;
                return None;
            }
        };
        self.last = now;
        let played = f64::from(packet.time.wrapping_sub(first).cast_signed()) / RATE;
        let took = now.saturating_sub(start) as f64 - played;
        self.fastest = took.min(self.fastest + passed as f64 * DRIFT);
        if took - self.fastest <= f64::from(self.latency) {
            return None;
        }
        if self.gaps.back().is_none_or(|last| now - last > TOGETHER) {
            self.gaps.push_back(now);
        }
        while self.gaps.front().is_some_and(|first| now - first > WITHIN) {
            self.gaps.pop_front();
        }
        if self.gaps.len() <= MOST_GAPS {
            return None;
        }
        let more = step_at(self.latency + 1);
        self.gaps.clear();
        if more <= self.latency {
            return None;
        }
        self.latency = more;
        // The program begins anew with that.
        self.start = None;
        Some(more)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Random;

    /// 10 minutes of sound, with what `late` says for each packet
    fn play(latency: u32, rate: f64, mut late: impl FnMut(u64) -> u64) -> u32 {
        let mut jitter = Jitter::new(latency);
        let mut before = 0;
        for i in 0..60_000_u64 {
            let sent = i as f64 * 10.0 * 48_000.0 / rate;
            let at = (1000 + sent as u64 + late(i)).max(before);
            before = at;
            let time = (u32::MAX - 5000).wrapping_add((i * 480) as u32);
            jitter.add(Packet { time }, at);
        }
        jitter.latency()
    }

    #[test]
    fn a_good_network_needs_no_more() {
        let mut random = Random::new(4);
        assert_eq!(play(60, 48_000.0, |_| random.below(40)), 60);
        // Sound cards that are a bit fast or slow
        assert_eq!(play(20, 48_005.0, |_| 3), 20);
        assert_eq!(play(20, 47_995.0, |_| 3), 20);
    }

    /// Some laptops look for others nearby: the radio is away for up to 90 ms, once in a second.
    #[test]
    fn one_step_is_enough() {
        let away = |i: u64| 90_u64.saturating_sub(i % 100 * 10);
        assert_eq!(play(60, 48_000.0, away), 150);
        assert_eq!(play(20, 48_000.0, away), 150);
        // Now and then doesn't matter.
        assert_eq!(
            play(60, 48_000.0, |i| if i % 1500 == 0 { 300 } else { 0 }),
            60
        );
    }

    #[test]
    fn it_ends_somewhere() {
        assert_eq!(
            play(60, 48_000.0, |i| if i % 200 < 20 { 450 } else { 0 }),
            400
        );
        assert_eq!(
            (first(20, false), first(20, true), first(70, false)),
            (20, 150, 150)
        );
        assert_eq!(first(9999, false), 400);
    }

    #[test]
    fn a_pause_is_no_gap() {
        let mut jitter = Jitter::new(20);
        for i in 0..50_u64 {
            // The time goes on where it was, though nothing was played for a while.
            let more = jitter.add(
                Packet {
                    time: i as u32 * 480,
                },
                i * 10 + i / 5 * 3000,
            );
            assert_eq!(more, None);
        }
        assert_eq!(jitter.latency(), 20);
    }

    #[test]
    fn only_packets() {
        let mut data = vec![0x80; 200];
        data[4..8].copy_from_slice(&7u32.to_be_bytes());
        assert_eq!(Packet::read(&data), Some(Packet { time: 7 }));
        assert_eq!(Packet::read(&data[..11]), None);
        assert_eq!(Packet::read(&vec![0x80; 1300]), None);
        data[0] = 0x40;
        assert_eq!(Packet::read(&data), None);
    }
}
