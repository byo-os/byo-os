//! When it is time for an app

use byo::tree::ObjectTree;
use byo_kit::objects::{Object, is, is_metered, text};

const MINUTE: i64 = 60;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;

/// Below this level, in percent, a battery isn't used for it.
const LOW: f64 = 20.0;

/// Who hasn't opened an app for so long doesn't need it to be new all the time, and who hasn't for longer doesn't need it at all.
const SELDOM: i64 = 7 * DAY;
const NEVER: i64 = 30 * DAY;
const SELDOM_EVERY: i64 = 6 * HOUR;

/// What is remembered about an app, as seconds since 1970
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Past {
    /// When someone has used it, or 0
    pub used: i64,
    /// When it has last done something, whether someone used it or not
    pub woken: i64,
    /// How often that hasn't worked since it last has
    pub failed: u32,
}

/// What the computer is like
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Now {
    /// It runs from a battery.
    pub on_battery: bool,
    /// Nothing should be done that nobody has asked for.
    pub is_sparing: bool,
}

impl Now {
    /// What isn't known, as on a computer without a battery, doesn't matter.
    pub fn of(tree: &ObjectTree) -> Self {
        let of = |kind: &str| tree.objects_of_type(kind).into_iter();
        let on_battery = of("battery").any(|b| text(b, "state") == "discharging");
        let level = |b: &Object| text(b, "level").parse().unwrap_or(100.0);
        let is_low = on_battery && of("battery").any(|b| level(b) < LOW);
        let saves = of("power-profile").any(|p| text(p, "chosen") == "power-saver");
        let is_offline = of("network").next().is_some()
            && !of("network").any(|n| text(n, "state") == "connected" && text(n, "kind") != "vpn");
        Self {
            on_battery,
            is_sparing: is_low || saves || is_offline || is_metered(of("network")),
        }
    }
}

/// When to wake an app that wants it every so many minutes. `None` if it has to be used first.
pub fn due(every: i64, past: Past, now: Now, time: i64) -> Option<i64> {
    let unused = time - past.used;
    if past.used == 0 || unused > NEVER {
        return None;
    }
    let mut pause = every.max(1) * MINUTE;
    if unused > SELDOM {
        pause = pause.max(SELDOM_EVERY);
    }
    if now.on_battery {
        pause *= 2;
    }
    pause = (pause << past.failed.min(6)).min(DAY.max(pause));
    // The clock may have been wrong.
    Some(past.woken.min(time) + pause)
}

/// Whether an app can be woken at all
pub fn every(app: &Object) -> Option<i64> {
    let minutes = text(app, "background").parse().ok();
    minutes.filter(|_| !is(app, "running") && !is(app, "starting"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use byo::parser::parse;

    fn now(commands: &str) -> Now {
        let mut tree = ObjectTree::new();
        tree.apply(&parse(commands).unwrap(), str::to_owned, |_, _| ());
        Now::of(&tree)
    }

    #[test]
    fn what_the_computer_is_like() {
        assert_eq!(now(""), Now::default());
        let wifi = "+network h:n kind=wifi state=connected";
        assert!(!now(wifi).is_sparing);
        assert!(now(&format!("{wifi} metered")).is_sparing);
        assert!(now("+network h:n kind=wifi state=available").is_sparing);
        let battery = now("+battery h:b level=70 state=discharging");
        assert!(battery.on_battery && !battery.is_sparing);
        assert!(now("+battery h:b level=12 state=discharging").is_sparing);
        assert!(!now("+battery h:b level=12 state=charging").is_sparing);
        assert!(now("+power-profile h:p chosen=power-saver").is_sparing);
    }

    #[test]
    fn when_it_is_time() {
        let time = 100 * DAY;
        let past = Past {
            used: time - HOUR,
            woken: time - HOUR,
            failed: 0,
        };
        let plain = Now::default();
        let after = |past: Past, now| due(30, past, now, time).map(|d| d - past.woken);
        assert_eq!(after(past, plain), Some(30 * MINUTE));
        let on_battery = Now {
            on_battery: true,
            ..plain
        };
        assert_eq!(after(past, on_battery), Some(HOUR));
        assert_eq!(after(Past { failed: 2, ..past }, plain), Some(2 * HOUR));
        assert_eq!(after(Past { failed: 60, ..past }, plain), Some(DAY));
        // Nobody uses it.
        let used = |used| Past { used, ..past };
        assert_eq!(after(used(time - 8 * DAY), plain), Some(6 * HOUR));
        assert_eq!(after(used(time - 31 * DAY), plain), None);
        assert_eq!(after(used(0), plain), None);
        // It was in the future.
        let wrong = Past {
            woken: time + 9 * DAY,
            ..past
        };
        assert_eq!(due(30, wrong, plain, time), Some(time + 30 * MINUTE));
    }
}
