//! Tells `byo-devices` that another device has opened a file here, for “Used recently” in Devices. Connections for shared
//! folders are always there, so only we know when someone uses them.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use byo_transfer::door::lock;

/// How often a device is mentioned at most. Whoever looks at a folder opens many files.
const PAUSE: Duration = Duration::from_secs(300);

pub struct Used {
    said: Mutex<HashMap<String, Instant>>,
    say: Box<dyn Fn(&str) + Send + Sync>,
}

impl Used {
    /// `say` gets the ID of a device.
    pub fn new(say: impl Fn(&str) + Send + Sync + 'static) -> Self {
        Self {
            said: Mutex::default(),
            say: Box::new(say),
        }
    }

    pub fn opened(&self, device: &str) {
        if self.is_due(device, Instant::now()) {
            (self.say)(device);
        }
    }

    fn is_due(&self, device: &str, now: Instant) -> bool {
        let mut said = lock(&self.said);
        said.retain(|_, then| now.saturating_duration_since(*then) < PAUSE);
        if said.contains_key(device) {
            return false;
        }
        said.insert(device.to_owned(), now);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn not_for_each_file() {
        let used = Used::new(|_| ());
        let now = Instant::now();
        assert!(used.is_due("phone", now));
        assert!(!used.is_due("phone", now + PAUSE / 2));
        assert!(used.is_due("tablet", now + PAUSE / 2));
        assert!(used.is_due("phone", now + PAUSE));
        assert!(!used.is_due("tablet", now + PAUSE));
    }
}
