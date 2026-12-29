//! When something is due, and whether it is possible now. Nothing here looks at a clock or a disk by itself.

use serde::{Deserialize, Serialize};

pub const HOUR: u64 = 3600;
pub const DAY: u64 = 24 * HOUR;

/// Backups start above the first one, and stop below the second one.
const START_LEVEL: f64 = 50.0;
const STOP_LEVEL: f64 = 20.0;

/// The longest break after failures
const LONGEST: u64 = DAY;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum Network {
    #[default]
    None,
    Metered,
    Free,
}

/// How it is with this computer
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Now {
    /// In seconds since 1970
    pub time: u64,
    /// In percent, while it runs on its battery
    pub battery: Option<f64>,
    pub network: Network,
    pub paused_until: Option<u64>,
    pub is_automatic: bool,
    /// What people have chosen
    pub on_battery: bool,
    pub on_metered: bool,
}

/// How it is with a place for backups
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Place {
    /// The disk is connected, or the device is online.
    pub is_there: bool,
    /// It is another device, so a network is needed.
    pub is_remote: bool,
    /// Seconds between backups
    pub every: u64,
}

/// What was done with a place, which has to be known after a restart as well
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Past {
    /// When it was added
    pub since: u64,
    pub last_good: u64,
    pub last_try: u64,
    /// Without anything that worked in between
    pub failures: u32,
    /// How many backups there were
    pub count: u64,
    pub forgotten: u64,
    pub pruned: u64,
    pub checked: u64,
    pub tested: u64,
    /// The number of the backup after which a part was read last
    pub read: u64,
    /// The backup, or the beginning, since which there was none, if people were told that it is long ago. That is only said once.
    pub warned: u64,
    /// So many steps of the first backup are done.
    pub stage: usize,
    pub is_whole: bool,
}

/// Why there is no backup now
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Why {
    Paused(u64),
    Off,
    /// The next one is then.
    NotDue(u64),
    /// It didn't work. The next try is then.
    Failed(u64),
    Away,
    NoNetwork,
    Metered,
    Battery,
}

/// What someone has asked for
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Asked {
    pub is_now: bool,
    /// They know that the network may cost something.
    pub on_metered: bool,
}

/// How long to wait after so many failures
pub fn pause(failures: u32) -> u64 {
    match failures {
        0 => 0,
        count => (HOUR << (count - 1).min(6)).min(LONGEST),
    }
}

pub fn next_time(past: &Past, every: u64) -> u64 {
    match past.last_good {
        // The first one, or the next step of it, is due at once.
        _ if !past.is_whole => 0,
        last => last.saturating_add(every),
    }
}

/// Whether to begin now
pub fn can_start(now: &Now, place: &Place, past: &Past, asked: Asked) -> Result<(), Why> {
    if !asked.is_now {
        if let Some(until) = now.paused_until.filter(|u| *u > now.time) {
            return Err(Why::Paused(until));
        }
        if !now.is_automatic {
            return Err(Why::Off);
        }
        // If the clock was ahead, the last one seems to be in the future. That is no reason to wait for years.
        let is_odd = past.last_good > now.time + HOUR;
        let next = next_time(past, place.every);
        if next > now.time && !is_odd {
            return Err(Why::NotDue(next));
        }
        let next = past.last_try.saturating_add(pause(past.failures));
        if past.failures > 0 && next > now.time && past.last_try <= now.time {
            return Err(Why::Failed(next));
        }
    }
    if place.is_remote {
        match now.network {
            Network::None => return Err(Why::NoNetwork),
            Network::Metered if !now.on_metered && !asked.on_metered => return Err(Why::Metered),
            _ => {}
        }
    }
    if !place.is_there {
        return Err(Why::Away);
    }
    let is_low = |level: f64| {
        level
            < if asked.is_now {
                STOP_LEVEL
            } else {
                START_LEVEL
            }
    };
    match now.battery {
        Some(_) if !asked.is_now && !now.on_battery => Err(Why::Battery),
        Some(level) if is_low(level) => Err(Why::Battery),
        _ => Ok(()),
    }
}

/// Why one that is going on has to stop, if it has to. A network that is gone for a while is no reason, as restic waits for it.
pub fn has_to_stop(now: &Now, place: &Place, asked: Asked) -> Option<Why> {
    if let Some(until) = now.paused_until.filter(|u| *u > now.time) {
        return Some(Why::Paused(until));
    }
    if now.battery.is_some_and(|level| level < STOP_LEVEL) {
        return Some(Why::Battery);
    }
    let is_metered = place.is_remote && now.network == Network::Metered;
    (is_metered && !now.on_metered && !asked.on_metered).then_some(Why::Metered)
}

/// What to do after a backup, in this order
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Care {
    /// Forget snapshots that nobody needs.
    Forget,
    /// Free the space of those.
    Prune,
    Check,
    /// Read a few packs, whether they are still what they were.
    Read,
    /// Restore some files, and compare them.
    Test,
}

pub fn care(now: &Now, past: &Past) -> Vec<Care> {
    let is_due =
        |last: u64, every: u64| now.time >= last.saturating_add(every) || last > now.time + HOUR;
    let mut all = Vec::new();
    if !past.is_whole {
        return all;
    }
    if is_due(past.forgotten, DAY) {
        all.push(Care::Forget);
    }
    // The rest takes long.
    if now.battery.is_some() {
        return all;
    }
    if is_due(past.pruned.max(past.since), 7 * DAY) {
        all.push(Care::Prune);
    }
    if is_due(past.checked.max(past.since), 7 * DAY) {
        all.push(Care::Check);
    }
    if past.count >= past.read + 10 {
        all.push(Care::Read);
    }
    if is_due(past.tested.max(past.since), 30 * DAY) {
        all.push(Care::Test);
    }
    all
}

/// Without a backup for so long, people hear about it.
const SILENCE: u64 = 7 * DAY;

/// How many days there was no backup, if that has to be said now. It is said once each time that they stop.
pub fn warning(now: &Now, past: &Past) -> Option<u64> {
    let last = past.last_good.max(past.since);
    let passed = now.time.saturating_sub(last);
    (passed >= SILENCE && past.warned != last).then_some(passed / DAY)
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: u64 = 1_800_000_000;

    fn now() -> Now {
        Now {
            time: START,
            network: Network::Free,
            is_automatic: true,
            on_battery: true,
            ..Now::default()
        }
    }

    fn there(is_remote: bool) -> Place {
        Place {
            is_there: true,
            is_remote,
            every: HOUR,
        }
    }

    fn done(ago: u64) -> Past {
        Past {
            since: START - 100 * DAY,
            last_good: START - ago,
            is_whole: true,
            ..Past::default()
        }
    }

    const BY_ITSELF: Asked = Asked {
        is_now: false,
        on_metered: false,
    };
    const BY_HAND: Asked = Asked {
        is_now: true,
        on_metered: false,
    };

    #[test]
    fn when_it_is_due() {
        let start = |now: &Now, past: &Past| can_start(now, &there(false), past, BY_ITSELF);
        assert_eq!(start(&now(), &Past::default()), Ok(()));
        assert_eq!(start(&now(), &done(HOUR)), Ok(()));
        assert_eq!(
            start(&now(), &done(60)),
            Err(Why::NotDue(START + HOUR - 60))
        );
        assert_eq!(can_start(&now(), &there(false), &done(60), BY_HAND), Ok(()));
        // The clock was a year ahead for the last one.
        let past = Past {
            last_good: START + 365 * DAY,
            ..done(0)
        };
        assert_eq!(start(&now(), &past), Ok(()));
        let failed = Past {
            failures: 2,
            last_try: START - HOUR,
            ..done(DAY)
        };
        assert_eq!(start(&now(), &failed), Err(Why::Failed(START + HOUR)));
        assert_eq!(
            [0, 1, 2, 3, 99].map(pause),
            [0, HOUR, 2 * HOUR, 4 * HOUR, DAY]
        );
        let paused = Now {
            paused_until: Some(START + 5),
            ..now()
        };
        assert_eq!(start(&paused, &done(DAY)), Err(Why::Paused(START + 5)));
        assert!(has_to_stop(&paused, &there(false), BY_HAND).is_some());
    }

    #[test]
    fn what_it_needs() {
        let start = |now: &Now, asked| can_start(now, &there(true), &done(DAY), asked);
        let on = |network, battery| Now {
            network,
            battery,
            ..now()
        };
        assert_eq!(
            start(&on(Network::None, None), BY_HAND),
            Err(Why::NoNetwork)
        );
        let metered = on(Network::Metered, None);
        assert_eq!(start(&metered, BY_HAND), Err(Why::Metered));
        let sure = Asked {
            on_metered: true,
            ..BY_HAND
        };
        assert_eq!(start(&metered, sure), Ok(()));
        assert_eq!(has_to_stop(&metered, &there(true), sure), None);
        assert_eq!(
            has_to_stop(&metered, &there(true), BY_ITSELF),
            Some(Why::Metered)
        );
        assert_eq!(has_to_stop(&metered, &there(false), BY_ITSELF), None);
        let half = on(Network::Free, Some(40.0));
        assert_eq!(start(&half, BY_ITSELF), Err(Why::Battery));
        assert_eq!(start(&half, BY_HAND), Ok(()));
        assert_eq!(has_to_stop(&half, &there(true), BY_ITSELF), None);
        let empty = on(Network::Free, Some(10.0));
        assert_eq!(
            has_to_stop(&empty, &there(true), BY_HAND),
            Some(Why::Battery)
        );
        let away = Place {
            is_there: false,
            ..there(false)
        };
        assert_eq!(
            can_start(&now(), &away, &done(DAY), BY_HAND),
            Err(Why::Away)
        );
    }

    #[test]
    fn taking_care() {
        let all = [Care::Forget, Care::Prune, Care::Check, Care::Test];
        assert_eq!(care(&now(), &done(0)), all);
        let on_battery = Now {
            battery: Some(90.0),
            ..now()
        };
        assert_eq!(care(&on_battery, &done(0)), [Care::Forget]);
        let past = Past {
            forgotten: START,
            pruned: START,
            checked: START,
            tested: START,
            count: 10,
            ..done(0)
        };
        assert_eq!(care(&now(), &past), [Care::Read]);
        assert!(care(&now(), &Past::default()).is_empty());
    }

    #[test]
    fn people_hear_about_it() {
        let warn = |days: u64, warned: u64| {
            let past = Past {
                warned,
                ..done(days * DAY)
            };
            warning(&now(), &past)
        };
        assert_eq!(warn(6, 0), None);
        assert_eq!(warn(8, 0), Some(8));
        // Only once, however long it takes
        for days in [8, 30, 90] {
            assert_eq!(warn(days, START - days * DAY), None);
        }
        // There was another one since.
        assert_eq!(warn(8, START - 30 * DAY), Some(8));
        let new = Past {
            since: START - 9 * DAY,
            ..Past::default()
        };
        assert_eq!(warning(&now(), &new), Some(9));
    }
}
