//! Which devices of one's own someone has agreed to on this one. It is only kept here, and never sent to anyone.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::account::{Added, Device, Log};
use crate::{DeviceId, TransportId};

/// An own device that isn't in here gets nothing.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Confirmed(BTreeMap<DeviceId, TransportId>);

impl Confirmed {
    /// Someone has agreed in front of this device. For one that got back in, nothing else is enough.
    pub fn confirm(&mut self, device: &Device) {
        self.0.insert(device.id, device.transport);
    }

    pub fn has(&self, device: &DeviceId) -> bool {
        self.0.contains_key(device)
    }

    pub fn forget(&mut self, device: &DeviceId) {
        self.0.remove(device);
    }

    /// When this device comes into an account, or was brought into another era by someone in front of it: all that are there.
    pub fn first(&mut self, log: &Log, me: &DeviceId) {
        self.0.clear();
        for device in log
            .state()
            .devices
            .values()
            .filter(|device| device.id != *me)
        {
            self.confirm(device);
        }
    }

    /// Whenever the log has changed. Those that were added by another device have been approved there. Others are forgotten.
    pub fn follow(&mut self, log: &Log, me: &DeviceId) {
        let devices = &log.state().devices;
        self.0.retain(|device, _| devices.contains_key(device));
        for device in devices
            .values()
            .filter(|device| device.id != *me && matches!(device.added, Added::Device(_)))
        {
            self.confirm(device);
        }
    }

    /// Whom to ask about.
    pub fn waiting(&self, log: &Log, me: &DeviceId) -> Vec<DeviceId> {
        log.state()
            .devices
            .keys()
            .filter(|device| *device != me && !self.has(device))
            .copied()
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::account::{Certificate, Info};
    use crate::keys::{DeviceKeys, RecoveryKey};

    #[test]
    fn whoever_got_back_in_waits() {
        let info = Info {
            name: "One".into(),
            kind: "laptop".into(),
            system: String::new(),
        };
        let (one, two, new) = (
            DeviceKeys::generate(),
            DeviceKeys::generate(),
            DeviceKeys::generate(),
        );
        let recovery = RecoveryKey::generate();
        let mut log = Log::create(&one, &info, &recovery, "Ana", 1).unwrap();
        let mut confirmed = Confirmed::default();
        let certificate = Certificate::new(&two, &info, &log.account(), &log.state().era).unwrap();
        log.add(&one, &certificate, false).unwrap();
        confirmed.follow(&log, &one.id());
        assert!(confirmed.has(&two.id()) && confirmed.waiting(&log, &one.id()).is_empty());

        log.recover(&recovery, &RecoveryKey::generate(), &new, &info, 2)
            .unwrap();
        let era = log.state().era;
        let agreed = log.rejoin(&one, &info, &era).unwrap();
        log.add(&new, &agreed, false).unwrap();
        confirmed.follow(&log, &one.id());
        assert_eq!(confirmed.waiting(&log, &one.id()), [new.id()]);
        assert!(!confirmed.has(&two.id()));
        confirmed.first(&log, &one.id());
        assert!(confirmed.has(&new.id()));
        let text = serde_json::to_string(&confirmed).unwrap();
        assert_eq!(serde_json::from_str::<Confirmed>(&text).unwrap(), confirmed);
        confirmed.forget(&new.id());
        assert!(!confirmed.has(&new.id()));
    }
}
