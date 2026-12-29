//! What others see of all this, as objects. All of it is worked out anew, and only what has changed is sent.

use std::collections::BTreeMap;

use byo::Prop;
use byo_kit::out::{flag, val};
use byo_kit::page::flag_if;
use byo_link::AccountId;
use byo_link::account::{Added, Device};
use byo_link::people::PersonState;

use super::Service;
use super::pair::near_id;
use crate::net::Way;

pub(super) type All = BTreeMap<String, (&'static str, Vec<Prop>)>;

const ACCOUNT: &str = "account";

fn list<T: AsRef<str>>(all: &[T]) -> String {
    all.iter().map(AsRef::as_ref).collect::<Vec<_>>().join(" ")
}

impl Service {
    pub(super) fn show(&mut self) {
        self.note_ends();
        let new = self.objects();
        let old = std::mem::take(&mut self.shown);
        self.out.page(|page| {
            for (id, (kind, _)) in &old {
                if new.get(id).is_none_or(|(k, _)| k != kind) {
                    page.remove(kind, id);
                }
            }
            for (id, (kind, props)) in &new {
                match old.get(id) {
                    Some((k, before)) if k == kind && before == props => {}
                    // With all props, so that those that aren't there any more go away.
                    _ => page.put(kind, id, props),
                }
            }
        });
        self.shown = new;
    }

    fn objects(&self) -> All {
        let mut all = All::new();
        all.insert(ACCOUNT.into(), ("link-account", self.account_props()));
        if let Some(log) = &self.log {
            for device in log.state().devices.values() {
                all.insert(
                    device.id.to_string(),
                    (
                        "linked-device",
                        self.device_props(device, &log.account(), true),
                    ),
                );
            }
        }
        for log in self.logs() {
            if self.is_own(&log.account()) {
                continue;
            }
            for device in log.state().devices.values() {
                all.insert(
                    device.id.to_string(),
                    (
                        "linked-device",
                        self.device_props(device, &log.account(), false),
                    ),
                );
            }
        }
        for person in self.people.notes.persons() {
            let state = match person.state {
                PersonState::Asked => "asked",
                PersonState::Asks => "asks",
                PersonState::Accepted => "accepted",
                PersonState::Blocked => "blocked",
            };
            let mut props = vec![
                val("name", person.name.clone()),
                val("groups", list(&person.groups)),
                val("state", state),
            ];
            props.extend(person.contact.map(|c| val("contact", c)));
            let account = &person.account;
            let address = person.address.or_else(|| self.said_address(account));
            props.extend(address.map(|a| val("address", a)));
            flag_if(
                &mut props,
                "trusts-me",
                self.kept.holding.contains_key(account),
            );
            flag_if(
                &mut props,
                "verified",
                self.people.is_verified(account) && !self.kept.recovered.contains(account),
            );
            flag_if(
                &mut props,
                "trusted",
                self.kept.ways.people.contains_key(account),
            );
            flag_if(
                &mut props,
                "recovering",
                self.kept.helping.contains_key(account),
            );
            let holding = self.kept.holding.get(account);
            let is_confirmed = holding.is_some_and(|h| h.told.is_some());
            flag_if(&mut props, "confirmed", is_confirmed);
            flag_if(
                &mut props,
                "recovered",
                self.kept.recovered.contains(account),
            );
            all.insert(account.to_string(), ("linked-person", props));
        }
        for group in self.people.notes.groups() {
            let kind = if group.id == "family" {
                "family"
            } else {
                "list"
            };
            // An `id` can't be one of the others here, as those have 53 characters or a dash.
            let props = vec![val("name", group.name), val("kind", kind)];
            all.insert(group.id, ("linked-group", props));
        }
        self.pass_objects(&mut all);
        self.group_objects(&mut all);
        self.managed_objects(&mut all);
        self.manager_objects(&mut all);
        self.help_objects(&mut all);
        self.backup_objects(&mut all);
        for (number, invite) in self.invites.iter().filter(|(_, i)| !i.is_for_help()) {
            all.insert(
                format!("i{number}"),
                ("link-invite", invite.props(self.is_asked_about(*number))),
            );
        }
        for (key, near) in &self.nearby {
            // Those that we know are there already.
            if near.name.is_empty() || self.peer(key).is_some() {
                continue;
            }
            let mut props = vec![
                val("name", near.name.clone()),
                val("kind", near.kind.clone()),
            ];
            flag_if(&mut props, "receiving", self.can_send_near(key));
            all.insert(near_id(key), ("nearby-device", props));
        }
        for (device, feature, time) in &self.uses {
            let props = vec![
                val("device", device.to_string()),
                val("feature", feature.name()),
                val("time", time.to_string()),
            ];
            all.insert(
                format!("use-{device}-{}", feature.name()),
                ("link-use", props),
            );
        }
        for (number, device, feature, time) in &self.refusals {
            let props = vec![
                val("device", device.to_string()),
                val("feature", feature.name()),
                val("time", time.to_string()),
            ];
            all.insert(format!("r{number}"), ("link-refusal", props));
        }
        for (number, mail) in &self.kept.mail {
            let props = vec![
                val("service", mail.service.clone()),
                val("device", mail.device.to_string()),
            ];
            all.insert(format!("m{number}"), ("mail-item", props));
        }
        all
    }

    /// The one that a device of someone has told us
    pub(super) fn said_address(&self, person: &AccountId) -> Option<String> {
        let mut devices = self.people.log(person)?.state().devices.values();
        let said = devices.find_map(|d| {
            let address = &self.kept.abouts.get(&d.transport)?.address;
            super::letters::split_address(address).map(|(name, host)| format!("{name}@{host}"))
        });
        said.filter(|_| self.is_helper(person))
    }

    pub(super) fn device_props(
        &self,
        device: &Device,
        account: &AccountId,
        is_own: bool,
    ) -> Vec<Prop> {
        let is_this = device.id == self.me();
        let line = self.lines.get(&device.transport);
        let state = match line {
            _ if is_this => "online",
            Some(_) => "online",
            None if self.asleep.contains(&device.transport) => "asleep",
            None => "offline",
        };
        let mut props = vec![
            val("name", device.name.clone()),
            val("kind", device.kind.clone()),
            val("system", device.system.clone()),
            val("state", state),
        ];
        if !is_own {
            props.push(val("person", account.to_string()));
        }
        flag_if(&mut props, "own", is_own);
        flag_if(&mut props, "this", is_this);
        flag_if(&mut props, "shared", device.shared);
        if let Some(route) = line.and_then(|l| l.route) {
            let way = match route.way {
                Way::Local => "local",
                Way::Direct => "direct",
                Way::Relayed => "relayed",
            };
            props.push(val("way", way));
            props.push(val("rtt", rounded(route.rtt).to_string()));
        }
        if let Some(seen) = self
            .kept
            .seen
            .get(&device.transport)
            .filter(|_| state != "online")
        {
            props.push(val("seen", seen.to_string()));
        }
        if is_own {
            props.extend(self.backup_props(&device.id, &device.transport));
        }
        if is_this {
            props.push(val(
                "services",
                list(&self.serving.iter().collect::<Vec<_>>()),
            ));
            return props;
        }
        if let Some(about) = self.kept.abouts.get(&device.transport) {
            props.push(val("services", list(&about.services)));
            props.push(val("may", list(&about.may)));
            props.push(val("granted", list(&about.granted)));
            flag_if(&mut props, "not-rejoined", is_own && about.is_unconfirmed);
        }
        props.extend(self.manage_prop(&device.transport));
        if is_own && !self.kept.confirmed.has(&device.id) {
            props.push(flag("unconfirmed"));
        }
        if let Some(lost) = self
            .kept
            .lost
            .get(&device.id)
            .filter(|l| is_own && l.is_locked)
        {
            props.push(val(
                "lost",
                if lost.is_heard { "locked" } else { "waiting" },
            ));
        }
        if is_own && device.added == Added::Recovery {
            // The log only says that much. Which of the ways it was is known to nobody but that device.
            props.push(val("joined", "recovery"));
        }
        props
    }

    fn account_props(&self) -> Vec<Prop> {
        let state = match (self.is_ready(), self.kept.is_signed_out) {
            (true, _) => "ready",
            (false, true) => "removed",
            (false, false) => "none",
        };
        let mut props = vec![val("state", state)];
        flag_if(&mut props, "signed-out", self.kept.is_signed_out);
        flag_if(&mut props, "paused", self.kept.is_paused);
        flag_if(
            &mut props,
            "lost",
            self.kept.lost_here.as_ref().is_some_and(|l| l.is_locked),
        );
        props.extend(self.visible.map(|v| val("visible", v.to_string())));
        if let Some(back) = &self.kept.back {
            let digits: Vec<&str> = self.back.digits.iter().map(|(_, d)| d.as_str()).collect();
            props.push(val("digits", list(&digits)));
            props.push(val("pieces", back.pieces.len().to_string()));
            props.extend(back.wait.map(|w| val("wait", w.to_string())));
        }
        let Some(log) = self.log.as_ref().filter(|_| self.is_ready()) else {
            return props;
        };
        let about = log.state();
        props.push(val("name", about.name.clone()));
        props.push(val("near", near_id(&self.keys.transport.id())));
        props.extend(self.receiving.map(|r| val("receiving", r.to_string())));
        if let Some(server) = about.servers.first() {
            let state = match () {
                () if self.server.is_uninvited => "uninvited",
                () if self.server.is_denied => "denied",
                () if self.server.is_there => "ready",
                () => "offline",
            };
            props.push(val("server", server.host.clone()));
            props.push(val("server-state", state));
            props.push(flag("passwords"));
        }
        props.extend(self.own_address().map(|a| val("address", a)));
        let ways = &self.kept.ways;
        let confirmed = about
            .devices
            .values()
            .filter(|d| d.id != self.me() && !d.shared);
        let recovery = [
            ("devices", confirmed.count() > 0),
            ("people", !ways.people.is_empty()),
            ("password", !ways.email.is_empty()),
            ("kit", ways.has_kit),
        ];
        let recovery: Vec<&str> = recovery
            .into_iter()
            .filter(|(_, is)| *is)
            .map(|(w, _)| w)
            .collect();
        props.push(val(
            "recovery",
            if recovery.is_empty() {
                "none".into()
            } else {
                list(&recovery)
            },
        ));
        if !ways.email.is_empty() {
            props.push(val("email", ways.email.clone()));
        }
        flag_if(&mut props, "recovering", self.is_recovering());
        let recovering = self.server.recovering.as_ref();
        props.extend(recovering.map(|r| val("recovering-until", r.until.to_string())));
        props.extend(self.wait_props());
        let remote = &self.kept.remote;
        flag_if(&mut props, "passphrase", !remote.keepers.is_empty());
        props.push(val("passphrase-when", remote.when.word()));
        flag_if(&mut props, "elsewhere", self.kept.elsewhere.is_some());
        props
    }
}

/// Every small change would be news for everyone who looks.
fn rounded(rtt: u32) -> u32 {
    match rtt {
        0..=9 => rtt,
        10..=99 => rtt / 5 * 5,
        _ => rtt / 20 * 20,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_changes_are_left_out() {
        assert_eq!([3, 12, 14, 119, 121].map(rounded), [3, 10, 10, 100, 120]);
        assert_eq!(list(&["a", "b"]), "a b");
    }
}
