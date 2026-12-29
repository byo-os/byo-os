//! Devices that were removed from our account. They hear that from us, also if they were off at that time, and get nothing else:
//! the log is signed, so each of them can check that it was really one of us. What came after that isn't for them, as one that was
//! stolen would learn about our new devices. This also has the end of the whole account.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use byo_link::account::Sync;
use byo_link::channel::Peer;
use byo_link::{DeviceId, TransportId};

use super::letters::{Letter, trouble};
use super::talk::Say;
use super::{Service, now, pair};
use crate::net::api::{Reply, Request};
use crate::store::Former;

/// How long one has to take the log. It is gone sooner, as it makes new keys then.
const PATIENCE: Duration = Duration::from_secs(10);
/// When it may ask again, if it didn't hear it. This is less than others wait after they were refused.
const AGAIN: Duration = Duration::from_secs(600);
const MOST: usize = 50;
/// How long to wait at most until all have heard that there is no account any more
const LAST: Duration = Duration::from_secs(20);
const DELETE: &str = "delete-account";

#[derive(Default)]
pub(super) struct Work {
    /// Our devices as we saw them last
    own: BTreeMap<DeviceId, TransportId>,
    told: BTreeMap<TransportId, Told>,
    /// How many messages for them are on their way to the server
    letters: usize,
    ending: Option<Ending>,
}

/// The account is being deleted.
struct Ending {
    seq: u64,
    since: Instant,
    is_asked: bool,
}

struct Told {
    since: Instant,
    is_over: bool,
}

impl Service {
    /// Something in our log is new. Tell those that aren't in it any more.
    pub(super) fn look_for_removed(&mut self) {
        let Some(log) = &self.log else {
            self.leaving = Work::default();
            return;
        };
        let state = log.state();
        let devices = state.devices.values().filter(|d| d.id != self.keys.id());
        let own = devices.map(|d| (d.id, d.transport)).collect();
        let before = std::mem::replace(&mut self.leaving.own, own);
        let gone = before
            .into_iter()
            .filter(|(device, _)| state.removed.contains(device));
        let gone: Vec<(DeviceId, TransportId)> = gone.collect();
        for (device, key) in gone {
            let former = Former {
                device,
                time: now(),
            };
            self.kept.former.insert(key, former);
            if self.kept.former.len() > MOST
                && let Some(oldest) = self
                    .kept
                    .former
                    .iter()
                    .min_by_key(|(_, f)| f.time)
                    .map(|(k, _)| *k)
            {
                self.kept.former.remove(&oldest);
            }
            self.dirty.kept = true;
            if !self.lines.contains_key(&key) {
                continue;
            }
            self.begin_goodbye(&key);
            self.say_last(&key);
        }
    }

    fn begin_goodbye(&mut self, key: &TransportId) {
        let told = Told {
            since: Instant::now(),
            is_over: false,
        };
        self.leaving.told.entry(*key).or_insert(told);
    }

    /// Those that may still connect
    pub(super) fn former(&self) -> impl Iterator<Item = &TransportId> {
        let is_over = |key: &TransportId| self.leaving.told.get(key).is_some_and(|t| t.is_over);
        self.kept.former.keys().filter(move |k| !is_over(*k))
    }

    pub(super) fn is_former(&self, key: &TransportId) -> bool {
        self.kept.former.contains_key(key) && self.device(key).is_none()
    }

    pub(super) fn is_former_peer(&self, peer: &Peer) -> bool {
        let former = self.kept.former.get(&peer.transport);
        let is_it =
            former.is_some_and(|f| f.device == peer.device) && self.is_former(&peer.transport);
        is_it && self.log.as_ref().is_some_and(|l| l.was_removed(peer))
    }

    /// The connection has shown before that it is this device.
    fn say_last(&self, key: &TransportId) {
        let (Some(log), Some(former)) = (&self.log, self.kept.former.get(key)) else {
            return;
        };
        for part in log.until_removal(&former.device) {
            self.say(key, &Say::Sync(part));
        }
    }

    /// It has come by itself. Whatever it has done in the meantime doesn't count for us.
    pub(super) fn greet_former(&mut self, key: &TransportId) -> bool {
        let is_former = self.is_former(key);
        if is_former {
            self.begin_goodbye(key);
            self.say_last(key);
        }
        is_former
    }

    pub(super) fn tick_leaving(&mut self) {
        let mut is_new = false;
        self.leaving.told.retain(|_, told| {
            let is_over = told.since.elapsed() >= PATIENCE;
            is_new |= is_over != told.is_over;
            told.is_over = is_over;
            let stays = told.since.elapsed() < AGAIN;
            is_new |= !stays;
            stays
        });
        self.dirty.network |= is_new;
        self.tick_ending();
    }

    /// Through its mailbox, so that it hears it from the server if we aren't there when it comes back.
    pub(super) fn tell_by_mail(&mut self, device: &DeviceId) {
        let Some(server) = self.own_server() else {
            return;
        };
        let (Some(log), Some(key)) = (&self.log, self.leaving.own.get(device).copied()) else {
            return;
        };
        for part in log.until_removal(device) {
            let Ok(data) = serde_json::to_vec(&Letter::Removed(part)) else {
                continue;
            };
            self.leaving.letters += 1;
            self.ask_server(
                server.clone(),
                Request::Send { to: key, data },
                |service, answer| {
                    service.leaving.letters = service.leaving.letters.saturating_sub(1);
                    if !matches!(answer, Ok(Reply::Done)) {
                        tracing::info!(
                            "a removed device can't be told through the server: {}",
                            trouble(&answer)
                        );
                    }
                },
            );
        }
    }

    // -- The end of the account ----------------------------------------------------------------------------------

    /// All other devices are removed, then the server forgets the account, and this one does at last.
    pub(super) fn delete_account(&mut self, seq: u64) {
        if !self.is_ready() {
            return self.fail(DELETE, seq, "not-ready");
        }
        if self.is_shared() {
            return self.fail(DELETE, seq, "denied");
        }
        if self.leaving.ending.is_some() {
            return self.fail(DELETE, seq, "busy");
        }
        let Some(server) = self.own_server() else {
            return self.begin_ending(seq);
        };
        // If it can't be reached, nothing should be gone yet.
        self.ask_server(server, Request::Box, move |service, answer| match answer {
            Ok(Reply::Box { .. }) => service.begin_ending(seq),
            other => service.fail(DELETE, seq, trouble(&other)),
        });
    }

    fn begin_ending(&mut self, seq: u64) {
        let me = self.me();
        let Some(mut log) = self
            .log
            .clone()
            .filter(|_| self.is_ready() && self.leaving.ending.is_none())
        else {
            return self.fail(DELETE, seq, "not-ready");
        };
        let others: Vec<DeviceId> = log
            .state()
            .devices
            .keys()
            .filter(|d| **d != me)
            .copied()
            .collect();
        for device in &others {
            if let Err(e) = log.remove(&self.keys, device) {
                return self.fail(DELETE, seq, pair::word(&e));
            }
        }
        // People who are connected see that nobody is left. For us, this one stays until the end.
        let mut last = log.clone();
        if last.remove(&self.keys, &me).is_ok() {
            let parts = Sync::answers(&last, &[]);
            for peer in self.talking() {
                if self.who_is(&peer).is_some_and(|w| !w.own) {
                    for part in &parts {
                        self.say(&peer, &Say::Sync(part.clone()));
                    }
                }
            }
        }
        self.log = Some(log);
        self.leaving.ending = Some(Ending {
            seq,
            since: Instant::now(),
            is_asked: false,
        });
        for device in &others {
            self.tell_by_mail(device);
        }
        self.log_changed();
    }

    fn tick_ending(&mut self) {
        let Some(ending) = self.leaving.ending.as_ref().filter(|e| !e.is_asked) else {
            return;
        };
        let (seq, is_late) = (ending.seq, ending.since.elapsed() > LAST);
        let server = self.own_server();
        let heads = self.log.as_ref().map(|l| l.heads());
        let has_all = server.is_none() || self.server.has == heads;
        let is_done =
            self.leaving.letters == 0 && has_all && !self.lines.keys().any(|k| self.is_former(k));
        if !is_done && !is_late {
            return;
        }
        let Some(server) = server else {
            return self.end_account(seq);
        };
        if let Some(ending) = &mut self.leaving.ending {
            ending.is_asked = true;
        }
        self.ask_server(
            server,
            Request::Delete,
            move |service, answer| match answer {
                Ok(Reply::Done) => service.end_account(seq),
                // This device is the only one that is left, so someone can try again here.
                other => {
                    service.leaving.ending = None;
                    service.fail(DELETE, seq, trouble(&other));
                }
            },
        );
    }

    fn end_account(&mut self, seq: u64) {
        self.leaving = Work::default();
        self.sign_out(false);
        self.respond(DELETE, seq, &[]);
    }
}
