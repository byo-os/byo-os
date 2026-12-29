//! What all devices have to agree on: one value for each setting, and when it was changed. It doesn't matter in which
//! order changes arrive, or how often: the last one counts.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::stamps::Stamp;

/// The domain of the themes that people have made themselves. Real ones can't have a name with `@`.
pub const THEMES: &str = "@theme";

/// Settings that were removed are remembered for that long, in milliseconds, for devices that come back late.
pub const KEPT: i64 = 180 * 86_400_000;

const MOST: usize = 10_000;
const LONGEST_NAME: usize = 100;

/// In bytes, as JSON
pub const LARGEST: usize = 128 * 1024;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Register {
    pub domain: String,
    pub key: String,
    /// Which kind of devices it is for, or empty for all
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub scope: String,
    /// `None` if it isn't set any more
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<Value>,
    pub stamp: Stamp,
}

type Key = (String, String, String);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Kept {
    #[serde(flatten)]
    register: Register,
    /// Our own number of the change, so that others can ask for what is new
    index: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(from = "Vec<Kept>", into = "Vec<Kept>")]
pub struct Registers {
    all: BTreeMap<Key, Kept>,
    last: u64,
}

impl From<Vec<Kept>> for Registers {
    fn from(all: Vec<Kept>) -> Self {
        let last = all.iter().map(|k| k.index).max().unwrap_or(0);
        let all = all.into_iter().map(|k| (k.register.id(), k)).collect();
        Self { all, last }
    }
}

impl From<Registers> for Vec<Kept> {
    fn from(registers: Registers) -> Self {
        registers.all.into_values().collect()
    }
}

/// A name of a domain or key that can be in a file, and in the name of one
pub fn is_name(name: &str) -> bool {
    let is_fine = |c: char| c.is_ascii_alphanumeric() || "._-".contains(c);
    (1..=LONGEST_NAME).contains(&name.len())
        && !name.starts_with(['.', '-'])
        && name.chars().all(is_fine)
}

impl Register {
    fn id(&self) -> Key {
        (self.domain.clone(), self.key.clone(), self.scope.clone())
    }

    /// Whether it can be kept and passed on, even if nobody here knows what it is
    pub fn is_sound(&self) -> bool {
        let is_domain = self.domain == THEMES || is_name(&self.domain);
        let is_scope = self.scope.is_empty() || is_name(&self.scope);
        let is_device = self.stamp.device.is_empty() || is_name(&self.stamp.device);
        // Keys with other characters are in quotes in the file, but ours have none.
        let size = self.value.as_ref().map_or(0, |v| v.to_string().len());
        is_domain && is_scope && is_device && is_name(&self.key) && size <= LARGEST
    }

    /// The later one, or the same for everyone if two are from the same time
    fn beats(&self, other: &Self) -> bool {
        let text = |r: &Self| r.value.as_ref().map(ToString::to_string);
        (&self.stamp, text(self)) > (&other.stamp, text(other))
    }
}

impl Registers {
    /// Returns whether it is newer than what was there.
    pub fn put(&mut self, register: Register) -> bool {
        let id = register.id();
        match self.all.get(&id) {
            Some(old) if !register.beats(&old.register) => return false,
            None if self.all.len() >= MOST => return false,
            _ => {}
        }
        self.last += 1;
        let index = self.last;
        self.all.insert(id, Kept { register, index });
        true
    }

    pub fn get(&self, domain: &str, key: &str, scope: &str) -> Option<&Register> {
        let id = (domain.to_owned(), key.to_owned(), scope.to_owned());
        self.all.get(&id).map(|k| &k.register)
    }

    pub fn of<'a>(&'a self, domain: &str) -> impl Iterator<Item = &'a Register> {
        let all = self.all.values().map(|k| &k.register);
        all.filter(move |r| r.domain == domain)
    }

    pub fn iter(&self) -> impl Iterator<Item = &Register> {
        self.all.values().map(|k| &k.register)
    }

    /// The number of the last change
    pub fn last(&self) -> u64 {
        self.last
    }

    /// The changes after a number, up to about so many bytes as JSON, the number of the last one of them, and whether
    /// there are more
    pub fn after(&self, index: u64, largest: usize) -> (Vec<&Register>, u64, bool) {
        let mut new: Vec<&Kept> = self.all.values().filter(|k| k.index > index).collect();
        new.sort_by_key(|k| k.index);
        let (mut some, mut upto, mut size) = (Vec::new(), index, 0);
        for kept in &new {
            let register = &kept.register;
            size += register.value.as_ref().map_or(0, |v| v.to_string().len()) + 400;
            if size > largest && !some.is_empty() {
                return (some, upto, true);
            }
            some.push(register);
            upto = kept.index;
        }
        // Those in between have changed since, or are gone.
        (some, self.last.max(index), false)
    }

    /// The clock was ahead, and is right now. Otherwise, nobody would take our changes.
    pub fn set_back(&mut self, clock: i64, mut stamp: impl FnMut() -> Stamp) {
        let ahead = self
            .all
            .values_mut()
            .filter(|k| k.register.stamp.is_ahead(clock));
        let mut ahead: Vec<_> = ahead.collect();
        ahead.sort_by(|a, b| a.register.stamp.cmp(&b.register.stamp));
        let mut last: Option<(Stamp, Stamp)> = None;
        for kept in ahead {
            // What was changed together stays together.
            let new = match &last {
                Some((old, new)) if *old == kept.register.stamp => new.clone(),
                _ => stamp(),
            };
            last = Some((kept.register.stamp.clone(), new.clone()));
            kept.register.stamp = new;
            self.last += 1;
            kept.index = self.last;
        }
    }

    /// Forget what was removed long ago. `is_done` says whether that has happened here, too.
    pub fn prune(&mut self, clock: i64, is_done: impl Fn(&Register) -> bool) {
        self.all.retain(|_, k| {
            let register = &k.register;
            register.value.is_some()
                || register.stamp.time.saturating_add(KEPT) > clock
                || !is_done(register)
        });
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// Random numbers that are the same each time
    pub struct Dice(pub u64);

    impl Dice {
        pub fn roll(&mut self, sides: u64) -> u64 {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (self.0 >> 33) % sides
        }
    }

    fn register(key: &str, value: u64, time: i64, device: &str) -> Register {
        Register {
            domain: "dock".into(),
            key: key.into(),
            scope: String::new(),
            value: (value > 0).then(|| value.into()),
            stamp: Stamp {
                time,
                count: 0,
                device: device.into(),
            },
        }
    }

    #[test]
    fn any_order_gives_the_same() {
        let mut dice = Dice(7);
        for _ in 0..50 {
            let mut changes: Vec<Register> = (0..60)
                .map(|_| {
                    let key = ["a", "b", "c"][dice.roll(3) as usize];
                    let device = ["x", "y", "z", "w"][dice.roll(4) as usize];
                    register(key, dice.roll(5), dice.roll(20) as i64, device)
                })
                .collect();
            let mut results = Vec::new();
            for _ in 0..4 {
                for i in (1..changes.len()).rev() {
                    changes.swap(i, dice.roll(i as u64 + 1) as usize);
                }
                let mut all = Registers::default();
                for change in changes.iter().chain(&changes[..10]) {
                    all.put(change.clone());
                }
                results.push(all.iter().cloned().collect::<Vec<_>>());
            }
            assert!(results.windows(2).all(|w| w[0] == w[1]));
        }
    }

    #[test]
    fn only_what_is_new_is_sent() {
        let mut all = Registers::default();
        for i in 1..=10 {
            assert!(all.put(register(&format!("k{i}"), i, 1, "x")));
        }
        assert!(!all.put(register("k1", 1, 1, "x")));
        let mut other = Registers::default();
        let (mut upto, mut rounds) = (0, 0);
        loop {
            let (some, next, has_more) = all.after(upto, 1500);
            some.into_iter().for_each(|r| assert!(other.put(r.clone())));
            (upto, rounds) = (next, rounds + 1);
            if !has_more {
                break;
            }
        }
        assert!(rounds > 2 && upto == 10);
        assert!(all.iter().eq(other.iter()));
        assert!(all.after(upto, 1500).0.is_empty());
        all.put(register("k3", 9, 2, "x"));
        assert_eq!(all.after(upto, 1500).0.len(), 1);
        // It stays the same on the disk.
        let text = serde_json::to_string(&all).unwrap();
        assert_eq!(serde_json::from_str::<Registers>(&text).unwrap(), all);
    }

    #[test]
    fn hostile_ones() {
        let fine = register("a", 1, 1, "x");
        assert!(fine.is_sound());
        let mut bad = vec![fine.clone(); 5];
        bad[0].domain = "../dock".into();
        bad[1].key = "a = 1\nb".into();
        bad[2].scope = "a/b".into();
        bad[3].stamp.device = "\u{1b}".into();
        bad[4].value = Some("x".repeat(LARGEST).into());
        assert!(bad.iter().all(|r| !r.is_sound()));
    }

    #[test]
    fn a_clock_is_corrected() {
        let mut all = Registers::default();
        all.put(register("a", 1, 9_000_000, "x"));
        all.put(register("b", 2, 9_000_000, "x"));
        all.put(register("c", 3, 10, "x"));
        let mut clock = crate::stamps::Clock::default();
        all.set_back(1000, || clock.next(1000, "x"));
        let stamp = |key| all.get("dock", key, "").unwrap().stamp.clone();
        assert_eq!(stamp("a"), stamp("b"));
        assert_eq!((stamp("a").time, stamp("c").time), (1000, 10));
        assert_eq!(all.after(3, 9999).0.len(), 2);
        // One that was removed is forgotten at some point.
        all.put(register("c", 0, 20, "x"));
        all.prune(30, |_| true);
        assert!(all.get("dock", "c", "").is_some());
        all.prune(KEPT + 30, |_| false);
        assert!(all.get("dock", "c", "").is_some());
        all.prune(KEPT + 30, |_| true);
        assert!(all.get("dock", "c", "").is_none());
    }
}
