//! When to work, and how much, so that nobody notices. This only decides, and knows nothing about the system.

use std::time::{Duration, Instant};

use crate::system::Short;

/// What is going on around us
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct World {
    pub is_on_battery: bool,
    /// In percent
    pub level: f64,
    pub saves_power: bool,
    /// Nobody has touched the computer for a while.
    pub is_idle: bool,
    /// Someone has paused it.
    pub is_paused: bool,
}

impl Default for World {
    fn default() -> Self {
        Self {
            is_on_battery: false,
            level: 100.0,
            saves_power: false,
            is_idle: false,
            is_paused: false,
        }
    }
}

/// What about the index itself is in the way
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Limits {
    pub is_disk_full: bool,
    pub is_too_large: bool,
    pub has_no_sandbox: bool,
}

/// How much may be done
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Work {
    Nothing,
    Names,
    /// Names, and what is in files that were changed today
    Today,
    Everything,
}

/// Why it isn't everything
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    Asked,
    DiskFull,
    Busy,
    LowBattery,
    PowerSaver,
    Battery,
    TooLarge,
    NoSandbox,
}

impl Reason {
    pub fn name(self) -> &'static str {
        match self {
            Self::Asked => "asked",
            Self::DiskFull => "disk-full",
            Self::Busy => "busy",
            Self::LowBattery => "low-battery",
            Self::PowerSaver => "power-saver",
            Self::Battery => "battery",
            Self::TooLarge => "budget",
            Self::NoSandbox => "no-sandbox",
        }
    }
}

/// Below this, in percent, only names
const LOW: f64 = 30.0;
/// How long one step of work is, about
pub const SLICE: Duration = Duration::from_millis(50);
/// How long to wait after others had to wait
const BUSY: Duration = Duration::from_secs(30);
/// The kernel looks at the last 2 seconds. What it says sooner after we have stopped can be about ourselves.
const WINDOW: Duration = Duration::from_secs(2);
const PROBE: Duration = Duration::from_millis(2500);

#[derive(Debug, Default)]
pub struct Pace {
    pub world: World,
    pub limits: Limits,
    /// Others need the computer until then.
    busy: Option<Instant>,
    /// We rest until then, to find out who it was.
    probe: Option<Instant>,
}

impl Pace {
    fn is_busy(&self, now: Instant) -> bool {
        self.busy.is_some_and(|b| b > now)
    }

    /// Nobody is there, and it costs nothing.
    fn is_free(&self) -> bool {
        self.world.is_idle && !self.world.is_on_battery && !self.world.saves_power
    }

    pub fn work(&self, now: Instant) -> (Work, Option<Reason>) {
        let World {
            is_on_battery,
            level,
            saves_power,
            is_paused,
            ..
        } = self.world;
        let all = [
            (is_paused, Work::Nothing, Reason::Asked),
            (self.limits.is_disk_full, Work::Nothing, Reason::DiskFull),
            (self.is_busy(now), Work::Nothing, Reason::Busy),
            (
                is_on_battery && level < LOW,
                Work::Names,
                Reason::LowBattery,
            ),
            (saves_power, Work::Names, Reason::PowerSaver),
            (self.limits.has_no_sandbox, Work::Names, Reason::NoSandbox),
            (self.limits.is_too_large, Work::Names, Reason::TooLarge),
            (is_on_battery, Work::Today, Reason::Battery),
        ];
        let first = all.into_iter().find(|(is_so, ..)| *is_so);
        first.map_or((Work::Everything, None), |(_, work, why)| (work, Some(why)))
    }

    /// Others had to wait for something. `rested` is since when we haven't done anything.
    pub fn press(&mut self, now: Instant, rested: Instant, short: Short) {
        // If nobody is there, only a lack of memory would harm someone.
        if self.is_free() && short != Short::Memory {
            return;
        }
        if now.duration_since(rested) >= WINDOW {
            self.busy = Some(now + BUSY);
            self.probe = None;
        } else {
            self.probe = Some(rested + PROBE);
        }
    }

    /// How long to rest after having worked for a while
    pub fn rest(&self, now: Instant, worked: Duration) -> Duration {
        let ends = [self.busy, self.probe].into_iter().flatten().max();
        let forced = ends.map_or(Duration::ZERO, |e| e.saturating_duration_since(now));
        let share = if self.is_free() {
            Duration::ZERO
        } else {
            worked * 3
        };
        forced.max(share.min(Duration::from_secs(5)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: Duration = Duration::from_secs(1);

    #[test]
    fn what_may_be_done() {
        let now = Instant::now();
        let work = |world, limits| {
            let pace = Pace {
                world,
                limits,
                ..Pace::default()
            };
            let (work, reason) = pace.work(now);
            (work, reason.map(Reason::name))
        };
        let world = World::default();
        let limits = Limits::default();
        assert_eq!(work(world, limits), (Work::Everything, None));
        let battery = World {
            is_on_battery: true,
            level: 80.0,
            ..world
        };
        assert_eq!(work(battery, limits), (Work::Today, Some("battery")));
        let low = World {
            level: 29.0,
            ..battery
        };
        assert_eq!(work(low, limits), (Work::Names, Some("low-battery")));
        // While it is being charged, that doesn't matter.
        assert_eq!(
            work(
                World {
                    level: 5.0,
                    ..world
                },
                limits
            )
            .0,
            Work::Everything
        );
        let paused = World {
            is_paused: true,
            ..low
        };
        assert_eq!(work(paused, limits), (Work::Nothing, Some("asked")));
        let full = Limits {
            is_disk_full: true,
            is_too_large: true,
            ..limits
        };
        assert_eq!(work(world, full), (Work::Nothing, Some("disk-full")));
    }

    #[test]
    fn who_makes_others_wait() {
        let start = Instant::now();
        let mut pace = Pace::default();
        assert_eq!(pace.rest(start, SLICE), SLICE * 3);
        // Maybe it was us.
        pace.press(start + SECOND, start, Short::Disk);
        assert_eq!(pace.work(start + SECOND).0, Work::Everything);
        assert_eq!(pace.rest(start + SECOND, SLICE), PROBE - SECOND);
        // It goes on without us.
        let later = start + Duration::from_millis(2200);
        pace.press(later, start, Short::Disk);
        assert_eq!(pace.work(later), (Work::Nothing, Some(Reason::Busy)));
        assert_eq!(pace.rest(later, SLICE), BUSY);
        assert_eq!(pace.work(later + BUSY), (Work::Everything, None));
    }

    #[test]
    fn nobody_is_there() {
        let start = Instant::now();
        let world = World {
            is_idle: true,
            ..World::default()
        };
        let mut pace = Pace {
            world,
            ..Pace::default()
        };
        assert_eq!(pace.rest(start, SLICE), Duration::ZERO);
        pace.press(start + PROBE, start, Short::Processor);
        assert_eq!(pace.work(start + PROBE).0, Work::Everything);
        pace.press(start + PROBE, start, Short::Memory);
        assert_eq!(pace.work(start + PROBE).0, Work::Nothing);
        pace.world.is_on_battery = true;
        assert_eq!(pace.rest(start + PROBE + BUSY, SLICE), SLICE * 3);
    }
}
