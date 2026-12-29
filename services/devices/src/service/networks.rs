//! In which networks we are and whether they cost something, and whether the screen is locked.

use byo_kit::objects::{Object, is, text};

use super::Service;

fn is_connected(network: &&Object) -> bool {
    text(network, "state") == "connected" && text(network, "kind") != "vpn"
}

impl Service {
    pub(super) fn is_metered(&self) -> bool {
        let all = self.tree.objects_of_type("network");
        let networks: Vec<&Object> = all.into_iter().filter(is_connected).collect();
        !networks.is_empty() && networks.iter().all(|n| is(n, "metered"))
    }

    pub(super) fn network_changed(&mut self) {
        if !self.is_metered() {
            self.metered = None;
        }
        self.outside.net.network_changed();
        self.dirty.network = true;
        self.dirty.shown = true;
    }

    /// The screen is locked, so nobody can be asked.
    pub(super) fn is_locked(&self) -> bool {
        let locks = self.tree.objects_of_type("lock");
        locks.iter().any(|l| !is(l, "open"))
    }
}
