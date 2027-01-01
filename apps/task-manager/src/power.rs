//! How much power the computer needs, what its battery does, and what keeps it awake.
//!
//! Only what the computer measures by itself is here. All of it is from files or programs that can take
//! a while, so this has a thread of its own.

use std::collections::HashSet;
use std::path::Path;
use std::process::Command;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use byo_kit::programs;
use byo_kit::{formats, here, tr, tr_later, trc};
use serde_json::Value;

use crate::gpu::number_of;
use crate::machine::Fact;
use crate::words::describe_duration;

const EVERY: Duration = Duration::from_secs(3);

/// Without news for longer than this, nobody knows it any more.
pub const FRESH: Duration = Duration::from_secs(8);

/// Processors count in steps that take a while.
const LEAST: Duration = Duration::from_millis(200);

/// What a number is about
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Computer,
    Processor,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Battery {
    /// In percent
    pub level: f64,
    /// In English, as it is also compared
    pub state: String,
    pub is_charging: bool,
    /// What goes in or out, in watts
    pub power: Option<f64>,
    /// Until it is full or empty, in seconds
    pub left: Option<u64>,
    pub facts: Vec<Fact>,
}

/// Someone who doesn't want the computer to sleep
#[derive(Debug, Clone, PartialEq)]
pub struct Awake {
    pub pid: Option<u32>,
    pub name: String,
    pub why: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Power {
    /// In watts, and of what
    pub used: Option<(f64, Source)>,
    pub battery: Option<Battery>,
    pub awake: Vec<Awake>,
    /// Why nobody knows how much is used, if that won't change by itself
    pub missing: Option<&'static str>,
}

const LOCKED: &str =
    tr_later!("Total power isn’t available. Only administrators can read it on this computer.");
const UNKNOWN: &str =
    tr_later!("Total power isn’t available. This computer doesn’t report it right now.");

/// Tell what there is as long as someone wants to know it.
pub fn watch(orders: &Receiver<bool>, tell: impl Fn(Power)) {
    let mut is_on = false;
    let mut meter = Meter::default();
    loop {
        let order = match is_on {
            true => orders.recv_timeout(EVERY),
            false => orders.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        match order {
            Ok(new) => is_on = new,
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        if is_on {
            tell(meter.read());
        }
    }
}

fn run(name: &str, arguments: &[&str]) -> Option<String> {
    programs::ask(Command::new(name).args(arguments), Duration::from_secs(10))
}

#[derive(Default)]
struct Meter {
    /// What processors have counted, and when
    last: Option<(Instant, Vec<Counter>)>,
}

/// One that counts microjoules, and begins again after the most that it can have
#[derive(Debug, Clone, PartialEq)]
struct Counter {
    name: String,
    count: u64,
    most: u64,
}

impl Meter {
    fn read(&mut self) -> Power {
        if cfg!(target_os = "macos") {
            let battery = run("ioreg", &["-r", "-w", "0", "-c", "AppleSmartBattery"]);
            let awake = run("pmset", &["-g", "assertions"]);
            let (battery, used) = parse_ioreg(&battery.unwrap_or_default());
            return Power {
                used: used.map(|w| (w, Source::Computer)),
                battery,
                awake: parse_assertions(&awake.unwrap_or_default()),
                missing: used.is_none().then_some(UNKNOWN),
            };
        }
        let battery = battery_of(Path::new("/sys/class/power_supply"));
        let empties = battery.as_ref().filter(|b| b.state == "On battery");
        let all = empties.and_then(|b| b.power);
        let root = Path::new("/sys/class/powercap");
        let counters = counters(root);
        // It takes two readings of a counter to know anything.
        let missing = match all.is_some() || !counters.is_empty() {
            true => None,
            false if is_locked(root) => Some(LOCKED),
            false => Some(UNKNOWN),
        };
        let processor = self.processors(counters);
        let used = all.map(|w| (w, Source::Computer));
        let inhibitors = run(
            "busctl",
            &[
                "--json=short",
                "call",
                "org.freedesktop.login1",
                "/org/freedesktop/login1",
                "org.freedesktop.login1.Manager",
                "ListInhibitors",
            ],
        );
        Power {
            used: used.or(processor.map(|w| (w, Source::Processor))),
            battery,
            awake: parse_inhibitors(&inhibitors.unwrap_or_default()),
            missing,
        }
    }

    fn processors(&mut self, new: Vec<Counter>) -> Option<f64> {
        let now = Instant::now();
        if self.last.as_ref().is_some_and(|(at, _)| now - *at < LEAST) {
            return None;
        }
        let (then, old) = self.last.replace((now, new.clone()))?;
        watts(&old, &new, now - then)
    }
}

/// All together, between two times
fn watts(old: &[Counter], new: &[Counter], time: Duration) -> Option<f64> {
    let counts = new.iter().filter_map(|new| {
        let old = old.iter().find(|o| o.name == new.name)?;
        let more = match new.count.checked_sub(old.count) {
            Some(more) => more,
            None => new.count + new.most.checked_sub(old.count)?,
        };
        Some(more as f64)
    });
    let counts: Vec<f64> = counts.collect();
    let sum = counts.iter().sum::<f64>() / 1e6;
    (!counts.is_empty() && !time.is_zero()).then_some(sum / time.as_secs_f64())
}

/// Whether there are counters that only others may read
fn is_locked(root: &Path) -> bool {
    let mut folders = std::fs::read_dir(root).into_iter().flatten().flatten();
    folders.any(|folder| {
        let count = std::fs::File::open(folder.path().join("energy_uj"));
        count.is_err_and(|e| e.kind() == std::io::ErrorKind::PermissionDenied)
    })
}

/// Whole processors. Most systems only let root read them.
fn counters(root: &Path) -> Vec<Counter> {
    let folders = std::fs::read_dir(root).into_iter().flatten().flatten();
    let counters = folders.filter_map(|folder| {
        let read = |name: &str| std::fs::read_to_string(folder.path().join(name)).ok();
        let number = |name: &str| read(name)?.trim().parse::<u64>().ok();
        // What is in them, such as `core`, is in this already. Some have it a second time as `-mmio`.
        let name = folder.file_name().into_string().ok()?;
        let is_whole = read("name")?.starts_with("package") && !name.contains("mmio");
        is_whole.then_some(())?;
        Some(Counter {
            name,
            count: number("energy_uj")?,
            most: number("max_energy_range_uj").unwrap_or(0),
        })
    });
    counters.collect()
}

/// The battery of the computer, or the first one if it has several
fn battery_of(root: &Path) -> Option<Battery> {
    let folders = std::fs::read_dir(root).into_iter().flatten().flatten();
    let mut folders: Vec<_> = folders.map(|f| f.path()).collect();
    folders.sort();
    folders.iter().find_map(|folder| {
        let read = |name: &str| {
            let text = std::fs::read_to_string(folder.join(name)).ok()?;
            Some(text.trim().to_owned())
        };
        battery_from(&read)
    })
}

fn battery_from(read: &dyn Fn(&str) -> Option<String>) -> Option<Battery> {
    // A mouse or so has its own.
    let is_ours = read("type")? == "Battery" && read("scope").as_deref() != Some("Device");
    is_ours.then_some(())?;
    // Some drivers have a sign for the direction, which the status says, too.
    let number = |name: &str| read(name)?.parse::<f64>().ok().map(f64::abs);
    let volts = number("voltage_now").map(|v| v / 1e6);
    let power = number("power_now").map(|p| p / 1e6);
    let power = power.or_else(|| Some(number("current_now")? / 1e6 * volts?));
    let power = power.filter(|p| *p > 0.0);
    let state = read("status").unwrap_or_default();
    let is_charging = state == "Charging";
    // Some count energy, others charge.
    let pair = |a: &str, b: &str| number(a).zip(number(b)).filter(|(_, most)| *most > 0.0);
    let filled = pair("energy_now", "energy_full");
    let left = filled.zip(power).and_then(|((now, full), power)| {
        let missing = if is_charging { full - now } else { now };
        Some((missing / 1e6 / power * 3600.0) as u64).filter(|s| (60..360_000).contains(s))
    });
    let health = pair("energy_full", "energy_full_design");
    let health = health.or_else(|| pair("charge_full", "charge_full_design"));
    let cycles = number("cycle_count").filter(|c| *c > 0.0);
    let model = read("model_name").filter(|m| !m.is_empty());
    let facts = [
        // Translators: The model of a computer or a part, such as a product name
        (tr!("Model"), model),
        (
            tr!("Voltage"),
            volts.map(|v| tr!("{number} V", number = formats::fixed(v, 1))),
        ),
        (
            // Translators: How worn a battery is
            trc!("battery", "Health"),
            health.map(|(now, new)| describe_share(now / new)),
        ),
        (tr!("Cycle count"), cycles.map(|c| format!("{c:.0}"))),
    ];
    let is_on_battery = state == "Discharging";
    Some(Battery {
        level: number("capacity")?,
        state: match &*state {
            "Discharging" => tr_later!("On battery").to_owned(),
            "Not charging" => tr_later!("Plugged in, not charging").to_owned(),
            _ => state,
        },
        is_charging,
        power,
        left: left.filter(|_| is_charging || is_on_battery),
        facts: known(facts),
    })
}

fn describe_share(share: f64) -> String {
    formats::percent(share)
}

fn known<const N: usize>(facts: [(&str, Option<String>); N]) -> Vec<Fact> {
    let facts = facts.into_iter();
    let facts = facts.filter_map(|(label, value)| Some((label.to_owned(), value?)));
    facts.collect()
}

/// The battery of a Mac, and how much all of it needs
fn parse_ioreg(text: &str) -> (Option<Battery>, Option<f64>) {
    let get = |name: &str| {
        let start = format!("\"{name}\" = ");
        let mut lines = text.lines();
        lines.find_map(|l| l.trim_start_matches([' ', '|']).strip_prefix(&start))
    };
    // Negative numbers can be written as if they had no sign.
    let number = |name: &str| {
        let value = get(name)?;
        let value = value.parse::<i64>().ok();
        Some(value.or_else(|| Some(get(name)?.parse::<u64>().ok()? as i64))? as f64)
    };
    let is = |name: &str| get(name) == Some("Yes");
    let used = get("PowerTelemetryData").and_then(|t| number_of(t, "SystemLoad"));
    let used = used.map(|milliwatts| milliwatts / 1000.0);
    let used = used.filter(|w| (0.01..2000.0).contains(w));
    let Some(level) = number("CurrentCapacity")
        .zip(number("MaxCapacity"))
        .filter(|(_, most)| *most > 0.0)
    else {
        return (None, used);
    };
    let volts = number("Voltage").map(|v| v / 1000.0);
    let current = number("InstantAmperage").or_else(|| number("Amperage"));
    let power = volts.zip(current).map(|(v, c)| (v * c / 1000.0).abs());
    let power = power.filter(|p| *p > 0.0);
    let (is_charging, is_plugged) = (is("IsCharging"), is("ExternalConnected"));
    let state = match (is_charging, is_plugged) {
        (true, _) => tr_later!("Charging"),
        (_, false) => tr_later!("On battery"),
        _ if is("FullyCharged") => tr_later!("Full"),
        _ => tr_later!("Plugged in, not charging"),
    };
    let health = number("AppleRawMaxCapacity").zip(number("DesignCapacity"));
    let health = health.filter(|(_, new)| *new > 0.0);
    let facts = [
        (
            tr!("Voltage"),
            volts.map(|v| tr!("{number} V", number = formats::fixed(v, 1))),
        ),
        (
            // Translators: How worn a battery is
            trc!("battery", "Health"),
            health.map(|(now, new)| describe_share((now / new).min(1.0))),
        ),
        (
            tr!("Cycle count"),
            number("CycleCount").map(|c| format!("{c:.0}")),
        ),
    ];
    // 65535 means that it doesn't know yet.
    let left = number("TimeRemaining").filter(|m| (1.0..6000.0).contains(m));
    let battery = Battery {
        level: level.0 / level.1 * 100.0,
        state: state.to_owned(),
        is_charging,
        power,
        left: left
            .map(|m| m as u64 * 60)
            .filter(|_| is_charging || !is_plugged),
        facts: known(facts),
    };
    let used = used.or(power.filter(|_| !is_plugged));
    (Some(battery), used)
}

/// From `pmset -g assertions`: `pid 412(coreaudiod): [0x1] 00:05:01 PreventUserIdleSystemSleep named: "…"`
fn parse_assertions(text: &str) -> Vec<Awake> {
    const KINDS: [&str; 5] = [
        "PreventUserIdleSystemSleep",
        "PreventSystemSleep",
        "NoIdleSleepAssertion",
        "PreventUserIdleDisplaySleep",
        "NoDisplaySleepAssertion",
    ];
    let mut seen = HashSet::new();
    let all = text.lines().filter_map(|line| {
        let (pid, rest) = line.trim().strip_prefix("pid ")?.split_once('(')?;
        let (name, rest) = rest.split_once("): ")?;
        let (about, why) = rest.split_once(" named: ")?;
        let is_one = about.split_whitespace().any(|w| KINDS.contains(&w));
        let pid = pid.parse().ok()?;
        // This one only does it while the screen is on.
        (is_one && name != "powerd" && seen.insert(pid)).then(|| Awake {
            pid: Some(pid),
            name: name.to_owned(),
            why: why.trim().trim_matches('"').to_owned(),
        })
    });
    all.collect()
}

/// What logind says: for each what it is about, who, why, how, and the user and process
fn parse_inhibitors(text: &str) -> Vec<Awake> {
    let Ok(answer) = serde_json::from_str::<Value>(text) else {
        return Vec::new();
    };
    let all = answer.pointer("/data/0").and_then(Value::as_array);
    let all = all.into_iter().flatten().filter_map(|one| {
        let text = |at: usize| one.get(at)?.as_str();
        let is_about = text(0)?.split(':').any(|w| matches!(w, "sleep" | "idle"));
        // The others only want to know it before.
        (is_about && text(3)?.starts_with("block")).then_some(())?;
        Some(Awake {
            pid: one.get(5).and_then(Value::as_u64)?.try_into().ok(),
            name: text(1)?.to_owned(),
            why: text(2)?.to_owned(),
        })
    });
    all.collect()
}

pub fn describe_watts(watts: f64) -> String {
    match watts {
        w if w < 0.0005 => tr!("{number} mW", number = 0),
        w if w < 0.1 => tr!("{number} mW", number = formats::number(w * 1000.0, 0)),
        w if w < 100.0 => tr!("{number} W", number = formats::fixed(w, 1)),
        w => tr!("{number} W", number = formats::number(w, 0)),
    }
}

/// What the battery does now
pub fn describe(battery: &Battery) -> String {
    let left = battery.left.map(describe_duration);
    let state = here!().of(&battery.state);
    match left {
        Some(left) if battery.is_charging => tr!("{state}, {time} until full", state, time = left),
        Some(left) => tr!("{state}, {time} remaining", state, time = left),
        None => state.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn processors() {
        let counter = |name: &str, count| Counter {
            name: name.into(),
            count,
            most: 10_000_000,
        };
        let old = [counter("a", 1_000_000), counter("b", 9_000_000)];
        let new = [counter("a", 5_000_000), counter("b", 1_000_000)];
        let time = Duration::from_secs(2);
        assert_eq!(watts(&old, &new, time), Some(3.0));
        assert_eq!(watts(&[], &new, time), None);
        let nowhere = Path::new("/nowhere");
        assert!(counters(nowhere).is_empty() && !is_locked(nowhere));
    }

    #[test]
    fn batteries() {
        let read = |name: &str| {
            let value = match name {
                "type" => "Battery",
                "status" => "Discharging",
                "capacity" => "78",
                "voltage_now" => "12000000",
                "current_now" => "-1500000",
                "energy_now" => "36000000",
                "energy_full" => "45000000",
                "energy_full_design" => "50000000",
                "cycle_count" => "120",
                _ => return None,
            };
            Some(value.to_owned())
        };
        let battery = battery_from(&read).unwrap();
        assert_eq!((battery.level, battery.power), (78.0, Some(18.0)));
        assert_eq!(describe(&battery), "On battery, 2 h 0 min remaining");
        let health = ("Health".to_owned(), "90%".to_owned());
        assert!(battery.facts.contains(&health));
        assert_eq!(battery_from(&|_| Some("Mains".into())), None);
    }

    #[test]
    fn macs() {
        let text = r#"+-o AppleSmartBattery  <class AppleSmartBattery, id 0x100000>
    {
      "PowerTelemetryData" = {"SystemPowerIn"=0,"SystemLoad"=7421,"BatteryPower"=7421}
      "CurrentCapacity" = 64
      "MaxCapacity" = 100
      "Voltage" = 12000
      "InstantAmperage" = 18446744073709551016
      "IsCharging" = No
      "ExternalConnected" = No
      "TimeRemaining" = 312
      "CycleCount" = 87
    }"#;
        let (battery, used) = parse_ioreg(text);
        let battery = battery.unwrap();
        assert_eq!(used, Some(7.421));
        assert_eq!((battery.level, battery.power), (64.0, Some(7.2)));
        assert_eq!(describe(&battery), "On battery, 5 h 12 min remaining");
        assert_eq!(parse_ioreg(""), (None, None));

        let text = "   pid 412(coreaudiod): [0x01] 00:05:01 PreventUserIdleSystemSleep named: \"com.apple.audio\"
   pid 99(powerd): [0x02] 00:05:01 PreventUserIdleSystemSleep named: \"Powerd - on\"
   pid 7(sharingd): [0x03] 00:05:01 UserIsActive named: \"x\"";
        let all = parse_assertions(text);
        assert_eq!(all.len(), 1);
        assert_eq!((all[0].pid, &*all[0].name), (Some(412), "coreaudiod"));
        assert_eq!(all[0].why, "com.apple.audio");
    }

    #[test]
    fn inhibitors() {
        let text = r#"{"type":"a(ssssuu)","data":[[
            ["sleep","NetworkManager","It has to go offline","delay",0,900],
            ["idle:sleep","Player","A film","block",1000,1234],
            ["handle-power-key","Desktop","It does that","block",1000,99]]]}"#;
        let all = parse_inhibitors(text);
        let player = Awake {
            pid: Some(1234),
            name: "Player".into(),
            why: "A film".into(),
        };
        assert_eq!(all, [player]);
        assert!(parse_inhibitors("no").is_empty());
    }

    #[test]
    fn numbers() {
        assert_eq!(describe_watts(0.0), "0 mW");
        assert_eq!(describe_watts(0.034), "34 mW");
        assert_eq!(describe_watts(7.42), "7.4 W");
        assert_eq!(describe_watts(120.4), "120 W");
    }
}
