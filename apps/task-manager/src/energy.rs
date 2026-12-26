//! How much energy each process uses.
//!
//! A Mac measures it for those of whoever asks. Nobody else does, so there it is a guess from what needs
//! energy: how much of a core and of graphics cards it uses, and how often it wakes a core up.

use std::collections::HashMap;
#[cfg(target_os = "linux")]
use std::path::PathBuf;
use std::time::Instant;

use crate::sampler::Process;

/// An average is over at most this many seconds.
const LONG: f64 = 300.0;

/// Each time a core wakes up costs about as much as if it was busy for this many seconds.
const WAKE: f64 = 0.0002;

/// Over less than this, it is only noise.
const LEAST: f64 = 0.2;

/// What a process has used ever. What can't be known is `None`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Reading {
    /// In nanojoules
    energy: Option<u64>,
    wakes: Option<u64>,
    /// In nanoseconds, of all graphics cards
    gpu: Option<u64>,
}

struct Known {
    at: Instant,
    reading: Reading,
    average: f64,
    /// How many seconds the average is about
    seconds: f64,
}

/// The number of a process, and when it has started
type Key = (u32, u64);

#[derive(Default)]
pub struct Meter {
    known: HashMap<Key, Known>,
    #[cfg(target_os = "linux")]
    cards: Cards,
}

/// Without a unit, as nobody has measured it. 100 is about what a core uses that is always busy.
fn guess(cpu: f64, wakes: f64, gpu: f64) -> f64 {
    cpu + gpu + wakes * WAKE * 100.0
}

impl Meter {
    /// Say for each how much it uses. Returns whether that is measured, in watts, and no guess.
    pub fn measure(&mut self, processes: &mut [Process]) -> bool {
        #[cfg(target_os = "linux")]
        self.cards.look(processes);
        let readings = processes.iter().map(|p| self.read(p));
        let readings: Vec<_> = readings.collect();
        self.learn(processes, &readings, Instant::now())
    }

    #[cfg(target_os = "macos")]
    fn read(&self, process: &Process) -> Reading {
        // Others can't be asked for.
        let pid = Some(process.pid).filter(|_| process.is_own);
        pid.and_then(usage_of).unwrap_or_default()
    }

    #[cfg(target_os = "linux")]
    fn read(&self, process: &Process) -> Reading {
        Reading {
            energy: None,
            wakes: wakes_of(process.pid),
            gpu: self.cards.time_of(process.pid),
        }
    }

    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    fn read(&self, _: &Process) -> Reading {
        Reading::default()
    }

    fn learn(&mut self, processes: &mut [Process], readings: &[Reading], now: Instant) -> bool {
        let is_measured = readings.iter().any(|r| r.energy.is_some_and(|e| e > 0));
        let mut known = HashMap::new();
        for (process, reading) in processes.iter_mut().zip(readings) {
            let key = (process.pid, process.started);
            let mut new = Known {
                at: now,
                reading: *reading,
                average: 0.0,
                seconds: 0.0,
            };
            if let Some(old) = self.known.get(&key) {
                let time = now
                    .saturating_duration_since(old.at)
                    .as_secs_f64()
                    .max(LEAST);
                let rate = |new: Option<u64>, old: Option<u64>| {
                    Some(new?.checked_sub(old?)? as f64 / time)
                };
                process.wakes = rate(reading.wakes, old.reading.wakes);
                let gpu = rate(reading.gpu, old.reading.gpu).map(|g| g / 1e7);
                process.energy = match is_measured {
                    true => rate(reading.energy, old.reading.energy).map(|e| e / 1e9),
                    false => {
                        let wakes = process.wakes.unwrap_or(0.0);
                        Some(guess(process.cpu, wakes, gpu.unwrap_or(0.0)))
                    }
                };
                (new.average, new.seconds) = (old.average, old.seconds);
                if let Some(energy) = process.energy {
                    new.seconds = (old.seconds + time).min(LONG);
                    new.average += (energy - old.average) * (time / new.seconds).min(1.0);
                    process.average = Some(new.average);
                }
            }
            known.insert(key, new);
        }
        self.known = known;
        is_measured
    }
}

/// What macOS has counted for a process
#[cfg(target_os = "macos")]
fn usage_of(pid: u32) -> Option<Reading> {
    unsafe extern "C" {
        fn proc_pid_rusage(pid: i32, flavor: i32, buffer: *mut u64) -> i32;
    }
    /// How many numbers `rusage_info_v6` has, with an ID in front that takes two of them
    const LENGTH: usize = 58;
    const WAKES: usize = 4;
    const BILLED: usize = 33;
    const ENERGY: usize = 42;
    let ask = |flavor: i32| {
        let mut info = [0u64; LENGTH + 6];
        // SAFETY: There is enough space for the largest of them, and all are made of such numbers.
        let result = unsafe { proc_pid_rusage(pid as i32, flavor, info.as_mut_ptr()) };
        (result == 0).then_some(info)
    };
    let info = match ask(6) {
        Some(info) => (info[WAKES], info[ENERGY].max(info[BILLED])),
        // Before macOS 13
        None => ask(4).map(|info| (info[WAKES], info[BILLED]))?,
    };
    Some(Reading {
        energy: Some(info.1),
        wakes: Some(info.0),
        gpu: None,
    })
}

/// How often its threads have waited for something, and had to be woken up then
#[cfg(target_os = "linux")]
fn wakes_of(pid: u32) -> Option<u64> {
    let threads = std::fs::read_dir(format!("/proc/{pid}/task")).ok()?;
    let status = threads
        .flatten()
        .filter_map(|t| std::fs::read_to_string(t.path().join("status")).ok());
    Some(status.filter_map(|s| parse_wakes(&s)).sum())
}

#[cfg(any(test, target_os = "linux"))]
fn parse_wakes(status: &str) -> Option<u64> {
    let mut lines = status.lines();
    let count = lines.find_map(|l| l.strip_prefix("voluntary_ctxt_switches:"))?;
    count.trim().parse().ok()
}

/// Which processes use a graphics card, as only their files say how much
#[cfg(target_os = "linux")]
#[derive(Default)]
struct Cards {
    files: HashMap<u32, Vec<PathBuf>>,
    count: u32,
}

#[cfg(target_os = "linux")]
impl Cards {
    /// Looking through all files takes a while, so this isn't done each time.
    const EVERY: u32 = 10;

    fn look(&mut self, processes: &[Process]) {
        let is_time = self.count.is_multiple_of(Self::EVERY);
        self.count = self.count.wrapping_add(1);
        if !is_time {
            return;
        }
        let own = processes.iter().filter(|p| p.is_own);
        let found = own.map(|p| (p.pid, card_files(p.pid)));
        self.files = found.filter(|(_, files)| !files.is_empty()).collect();
    }

    fn time_of(&self, pid: u32) -> Option<u64> {
        let files = self.files.get(&pid)?.iter();
        let texts = files.filter_map(|f| std::fs::read_to_string(f).ok());
        sum_up(texts)
    }
}

#[cfg(target_os = "linux")]
fn card_files(pid: u32) -> Vec<PathBuf> {
    let files = std::fs::read_dir(format!("/proc/{pid}/fd"));
    let files = files.into_iter().flatten().flatten();
    let cards = files.filter(|file| {
        let target = std::fs::read_link(file.path());
        target.is_ok_and(|t| t.starts_with("/dev/dri"))
    });
    let info = |file: std::fs::DirEntry| {
        let folder = PathBuf::from(format!("/proc/{pid}/fdinfo"));
        folder.join(file.file_name())
    };
    cards.map(info).collect()
}

/// The time of all parts of the cards. Several files can be about the same.
#[cfg(any(test, target_os = "linux"))]
fn sum_up(files: impl Iterator<Item = String>) -> Option<u64> {
    let clients: HashMap<_, _> = files.filter_map(|f| parse_card(&f)).collect();
    (!clients.is_empty()).then(|| clients.values().sum())
}

/// What is the same for the same thing, and its time
#[cfg(any(test, target_os = "linux"))]
fn parse_card(info: &str) -> Option<([String; 2], u64)> {
    let get = |name: &str| {
        let mut lines = info.lines().filter_map(|l| l.split_once(':'));
        lines
            .find(|(n, _)| *n == name)
            .map(|(_, v)| v.trim().to_owned())
    };
    let id = [get("drm-pdev").unwrap_or_default(), get("drm-client-id")?];
    let engines = info.lines().filter_map(|line| {
        let (_, value) = line.strip_prefix("drm-engine-")?.split_once(':')?;
        value.trim().strip_suffix(" ns")?.parse::<u64>().ok()
    });
    Some((id, engines.sum()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn process(cpu: f64) -> Process {
        Process {
            pid: 5,
            cpu,
            ..Process::default()
        }
    }

    #[test]
    fn guesses() {
        let start = Instant::now();
        let mut meter = Meter::default();
        let reading = |wakes, gpu| Reading {
            energy: None,
            wakes: Some(wakes),
            gpu,
        };
        let mut all = [process(10.0)];
        assert!(!meter.learn(&mut all, &[reading(100, Some(0))], start));
        assert_eq!((all[0].energy, all[0].average), (None, None));
        let mut all = [process(10.0)];
        let new = [reading(1100, Some(500_000_000))];
        meter.learn(&mut all, &new, start + Duration::from_secs(2));
        // Half of a card for one of two seconds, and 500 times each second
        assert_eq!(all[0].wakes, Some(500.0));
        assert_eq!(all[0].energy, Some(10.0 + 25.0 + 10.0));
        assert_eq!(all[0].average, Some(45.0));
        let mut all = [process(15.0)];
        meter.learn(&mut all, &new, start + Duration::from_secs(4));
        assert_eq!(all[0].energy, Some(15.0));
        assert_eq!(all[0].average, Some(30.0));
    }

    #[test]
    fn measured() {
        let start = Instant::now();
        let mut meter = Meter::default();
        let reading = |energy| Reading {
            energy,
            ..Reading::default()
        };
        let mut all = [process(1.0), process(1.0)];
        all[1].pid = 6;
        assert!(meter.learn(&mut all, &[reading(Some(1)), reading(None)], start));
        let new = [reading(Some(3_000_000_001)), reading(None)];
        assert!(meter.learn(&mut all, &new, start + Duration::from_secs(2)));
        assert_eq!(all[0].energy, Some(1.5));
        assert_eq!(all[1].energy, None, "nobody may know it");
    }

    #[test]
    fn files() {
        assert_eq!(
            parse_wakes("Name: x\nvoluntary_ctxt_switches:\t42\n"),
            Some(42)
        );
        let card = "pos: 0\ndrm-driver: i915\ndrm-client-id: 7\ndrm-pdev: 0000:00:02.0
drm-engine-render: 1000 ns\ndrm-engine-copy: 20 ns\ndrm-engine-capacity-video: 2";
        let other = card.replace("client-id: 7", "client-id: 8");
        let files = [card.to_owned(), card.to_owned(), other, "pos: 0".to_owned()];
        assert_eq!(sum_up(files.into_iter()), Some(2040));
        assert_eq!(sum_up(std::iter::empty()), None);
    }
}
