//! Guest passes: a text for a QR code, with which someone who isn't a contact may play, print or send something here until the end
//! of the day or the next one. This has both sides of it. Nothing of it is kept after a restart, and it makes nobody a contact.

use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

use byo::Prop;
use byo_kit::out::{flag, val};
use byo_kit::props::{get, number};
use byo_kit::tr;
use byo_link::channel::Peer;
use byo_link::frame::{Header, PAIR, Refusal};
use byo_link::grants::{Answer, Feature};
use byo_link::visit::Proof;
use byo_link::visit::guest::{FEATURES, GuestTicket, MOST_DEVICES, Welcome};
use byo_link::{DeviceId, TransportId, plain_name};
use byo_peers::wire;
use serde::{Deserialize, Serialize};

use super::objects::All;
use super::pair::{near_id, word};
use super::streams::{Stream, What, is_service};
use super::{Service, now};
use crate::clock;
use crate::net::api::text;
use crate::net::{Held, Places, Verdict};

const GUEST: &str = "guest";
/// What the text begins with. A QR code may have it in capital letters.
const FRONT: &str = "byo-guest1:";
const MOST_VISITS: usize = 4;
const MOST_HOSTS: usize = 20;
const MOST_SERVICES: usize = 20;
/// How long it may take until the other side has answered
const PATIENCE: Duration = Duration::from_secs(60);
/// How long one is shown after it is over
const AFTER: Duration = Duration::from_secs(60);

#[derive(Default)]
pub(super) struct Work {
    /// Those that this device has given out
    given: BTreeMap<u64, Given>,
    /// Those that are about to be used here
    visits: BTreeMap<u64, Visit>,
    /// Where this device is a guest
    hosts: BTreeMap<DeviceId, Host>,
}

struct Given {
    /// Of `Guests`
    pass: u32,
    features: Vec<Feature>,
    text: String,
    until: u64,
}

struct Visit {
    ticket: GuestTicket,
    /// What has gone wrong, or nothing if it works
    result: Option<Result<String, String>>,
    since: Instant,
}

struct Host {
    peer: Peer,
    name: String,
    kind: String,
    features: BTreeSet<Feature>,
    services: Vec<String>,
    until: u64,
    places: Places,
}

/// What the guest says first
#[derive(Serialize, Deserialize)]
pub(super) struct Enter {
    pub proof: Proof,
    /// It isn't a guest, but a device that should be managed by a team.
    #[serde(default)]
    pub is_setup: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(super) enum Entered {
    Welcome {
        welcome: Welcome,
        name: String,
        kind: String,
        /// What can be opened with it
        services: Vec<String>,
    },
    /// The log of a team
    Setup {
        #[serde(with = "text")]
        team: Vec<u8>,
    },
    No(String),
}

fn names(features: impl IntoIterator<Item = Feature>) -> String {
    features
        .into_iter()
        .map(Feature::name)
        .collect::<Vec<_>>()
        .join(" ")
}

/// Whether someone has typed or scanned one of these
pub(super) fn is_pass(text: &str) -> bool {
    text.get(..FRONT.len())
        .is_some_and(|front| front.eq_ignore_ascii_case(FRONT))
}

fn number_of(props: &[Prop]) -> Option<u64> {
    get(props, "invite")?
        .rsplit(':')
        .next()?
        .strip_prefix('i')?
        .parse()
        .ok()
}

impl Work {
    pub fn has_given(&self) -> bool {
        !self.given.is_empty()
    }

    /// Whether we need a network, although there may be no account here
    pub fn is_visiting(&self) -> bool {
        !self.hosts.is_empty() || self.visits.values().any(|v| v.result.is_none())
    }

    /// A device without a server may need the relay of the one that it wants to reach.
    pub fn relay(&self) -> Option<String> {
        let waiting = self.visits.values().filter(|v| v.result.is_none());
        let wanted = waiting
            .filter_map(|v| v.ticket.meeting.relay.clone())
            .next();
        wanted.or_else(|| self.hosts.values().find_map(|h| h.places.relay.clone()))
    }
}

impl Service {
    // -- Here, where the guests come ---------------------------------------------------------------------------------------

    pub(super) fn invite_guest(&mut self, seq: u64, props: &[Prop]) {
        if !self.is_ready() || self.kept.is_paused {
            return self.fail("invite", seq, "not-ready");
        }
        // Whom a child lets in is up to the adults.
        if self.is_child() {
            return self.fail("invite", seq, "not-allowed");
        }
        let features = get(props, "features")
            .unwrap_or_default()
            .split_whitespace()
            .map(Feature::parse);
        let features: Option<BTreeSet<Feature>> = features.collect();
        let features: Vec<Feature> = features.unwrap_or_default().into_iter().collect();
        let until = number(props, "until").map(|u| u.max(0.0) as u64);
        let (meeting, time) = (self.meeting(), clock::for_grants());
        // Without an end, it is for today.
        let end = until.unwrap_or_else(|| {
            let next_day = byo_link::visit::guest::latest(time);
            next_day.saturating_sub(86_400)
        });
        match self
            .guests
            .invite(&features, Some(end), MOST_DEVICES, &meeting, time)
        {
            Ok((pass, text)) => {
                let number = self.number();
                let given = Given {
                    pass,
                    features,
                    text,
                    until: end,
                };
                self.passes.given.insert(number, given);
                self.dirty.shown = true;
                self.dirty.network = true;
                self.respond_invite("invite", seq, number);
            }
            Err(byo_link::Error::NotAllowed(_)) => self.fail("invite", seq, "not-allowed"),
            Err(e) => self.fail("invite", seq, word(&e)),
        }
    }

    /// False if it isn't one of these
    pub(super) fn cancel_pass(&mut self, props: &[Prop]) -> bool {
        let Some(number) = number_of(props) else {
            return false;
        };
        if let Some(given) = self.passes.given.remove(&number) {
            self.guests.cancel(given.pass);
            self.close_guests();
        } else if self.passes.visits.contains_key(&number) {
            self.visit_failed(number, "cancelled");
        } else {
            return false;
        }
        self.dirty.shown = true;
        self.dirty.network = true;
        true
    }

    /// Someone wants to show that they have a pass.
    pub(super) fn guest_came(&mut self, stream: u64, peer: TransportId, held: Held) {
        let is_open = self.passes.has_given() || self.has_codes();
        if self.is_child() || self.kept.is_paused || !is_open {
            return held.say(Verdict::No(Refusal::Denied));
        }
        held.say(Verdict::Talk);
        let what = What::Guest;
        self.streams.insert(stream, Stream { peer, held, what });
    }

    pub(super) fn guest_said(&mut self, stream: u64, data: &[u8]) {
        let Some(there) = self.streams.remove(&stream) else {
            return;
        };
        let Some(peer) = self.strangers.get(&there.peer).cloned() else {
            return;
        };
        let entered = serde_json::from_slice::<Enter>(data).map_err(|_| byo_link::Error::WrongCode);
        if let Ok(Enter {
            proof,
            is_setup: true,
        }) = &entered
        {
            let answer = self.code_shown(&peer, proof);
            if let Ok(data) = serde_json::to_vec(&answer) {
                there.held.say(Verdict::Frame(data));
            }
            return;
        }
        let entered = entered.and_then(|e| {
            self.guests
                .enter(&self.keys, &peer, &e.proof, clock::for_grants())
        });
        let answer = match entered {
            // For someone that we know, only the grants count.
            Ok(_) if !self.is_nobody(&there.peer) => Entered::No("known".into()),
            Ok(welcome) => {
                let is_for = |s: &&String| {
                    let served = self.served.get(*s);
                    served.is_some_and(|f| f.iter().any(|f| welcome.features.contains(f)))
                };
                Entered::Welcome {
                    name: self.own_name(),
                    kind: self.outside.info.kind.clone(),
                    services: self
                        .serving
                        .iter()
                        .filter(is_for)
                        .take(MOST_SERVICES)
                        .cloned()
                        .collect(),
                    welcome,
                }
            }
            Err(e) => Entered::No(word(&e).into()),
        };
        // The stream ends once that is written.
        if let Ok(data) = serde_json::to_vec(&answer) {
            there.held.say(Verdict::Frame(data));
        }
    }

    pub(super) fn is_guest(&self, peer: &Peer, feature: Feature) -> bool {
        self.guests
            .answer(peer, feature, false, clock::for_grants())
            != Answer::Never
    }

    /// What programs here hear about a guest. The name is only what they say.
    pub(super) fn shown_guest(
        &self,
        key: &TransportId,
        name: String,
        feature: Feature,
    ) -> wire::Peer {
        wire::Peer {
            device: near_id(key),
            name,
            group: GUEST.into(),
            feature: feature.name().into(),
            ..wire::Peer::default()
        }
    }

    /// Nobody goes on whose pass is over.
    fn close_guests(&mut self) {
        let mut over = Vec::new();
        for (number, stream) in &self.streams {
            if let What::Near {
                feature,
                is_guest: true,
            } = &stream.what
                && !self
                    .strangers
                    .get(&stream.peer)
                    .is_some_and(|p| self.is_guest(p, *feature))
            {
                over.push(*number);
            }
        }
        for number in over {
            self.streams.remove(&number);
        }
    }

    // -- There, as a guest ---------------------------------------------------------------------------------------------------

    pub(super) fn use_pass(&mut self, seq: u64, text: &str) {
        let ticket = match GuestTicket::parse(text, clock::for_grants()) {
            Ok(ticket) => ticket,
            Err(e) => return self.fail("join", seq, word(&e)),
        };
        let to = ticket.meeting.key;
        let why = match () {
            () if self.kept.is_paused => Some("not-ready"),
            () if to == self.keys.transport.id() => Some("self"),
            () if self.peer(&to).is_some() => Some("known"),
            () if self.passes.visits.len() >= MOST_VISITS
                || self.passes.hosts.len() >= MOST_HOSTS =>
            {
                Some("busy")
            }
            () => None,
        };
        if let Some(why) = why {
            return self.fail("join", seq, why);
        }
        let places = Places {
            relay: ticket.meeting.relay.clone(),
            addresses: ticket.meeting.addresses.clone(),
        };
        let number = self.number();
        let visit = Visit {
            ticket,
            result: None,
            since: Instant::now(),
        };
        self.passes.visits.insert(number, visit);
        // The endpoint has to be there before it can connect.
        self.set_up();
        let (stream, held) = self.outside.net.visit(to, places, Header::new(None, PAIR));
        let what = What::Visit(number);
        self.streams.insert(
            stream,
            Stream {
                peer: to,
                held,
                what,
            },
        );
        self.dirty.shown = true;
        self.dirty.network = true;
        self.respond_invite("join", seq, number);
    }

    pub(super) fn visit_started(&mut self, number: u64, stream: u64, key: &TransportId) {
        if self.manage.is_entering(number) {
            return self.setup_started(number, stream, key);
        }
        let (Some(visit), Some(host)) = (self.passes.visits.get(&number), self.strangers.get(key))
        else {
            return self.visit_failed(number, "failed");
        };
        let proof = visit.ticket.proof(&self.keys, host).map_err(|e| word(&e));
        let enter = proof.map(|proof| Enter {
            proof,
            is_setup: false,
        });
        match enter.and_then(|e| serde_json::to_vec(&e).map_err(|_| "failed")) {
            Ok(data) => self.send(stream, data),
            Err(why) => self.visit_failed(number, why),
        }
    }

    pub(super) fn visit_said(&mut self, number: u64, key: &TransportId, data: &[u8]) {
        if self.manage.is_entering(number) {
            return self.setup_said(number, key, data);
        }
        let host = self.strangers.get(key).cloned();
        let (Some(visit), Some(peer)) = (self.passes.visits.get_mut(&number), host) else {
            return;
        };
        if visit.result.is_some() {
            return;
        }
        let (welcome, name, kind, services) = match serde_json::from_slice(data) {
            Ok(Entered::Welcome {
                welcome,
                name,
                kind,
                services,
            }) => (welcome, name, kind, services),
            Ok(Entered::No(why)) => {
                let known = ["expired", "known", "used", "wrong"];
                let why = known.into_iter().find(|k| *k == why).unwrap_or("failed");
                return self.visit_failed(number, why);
            }
            _ => return self.visit_failed(number, "failed"),
        };
        let host = Host {
            name: Some(plain_name(&name))
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| tr!("Unnamed Device").into()),
            kind: kind
                .chars()
                .filter(char::is_ascii_lowercase)
                .take(20)
                .collect(),
            features: welcome
                .features
                .into_iter()
                .filter(|f| FEATURES.contains(f))
                .collect(),
            services: services
                .into_iter()
                .filter(|s| is_service(s))
                .take(MOST_SERVICES)
                .collect(),
            until: welcome.until.min(visit.ticket.until),
            places: Places {
                relay: visit.ticket.meeting.relay.clone(),
                addresses: visit.ticket.meeting.addresses.clone(),
            },
            peer,
        };
        visit.result = Some(Ok(host.name.clone()));
        visit.since = Instant::now();
        self.passes.hosts.insert(host.peer.device, host);
        self.streams
            .retain(|_, s| !matches!(s.what, What::Visit(n) if n == number));
        self.dirty.shown = true;
        self.dirty.network = true;
    }

    pub(super) fn visit_failed(&mut self, number: u64, why: &str) {
        if self.manage.is_entering(number) {
            return self.setup_failed(number, why);
        }
        self.streams
            .retain(|_, s| !matches!(s.what, What::Visit(n) if n == number));
        if let Some(visit) = self
            .passes
            .visits
            .get_mut(&number)
            .filter(|v| v.result.is_none())
        {
            visit.result = Some(Err(why.to_owned()));
            visit.since = Instant::now();
            self.dirty.shown = true;
            self.dirty.network = true;
        }
    }

    fn host(&self, key: &TransportId) -> Option<&Host> {
        // Once we know each other, only what they allow counts.
        let host = self
            .passes
            .hosts
            .values()
            .find(|h| h.peer.transport == *key)?;
        (host.until > now() && self.peer(key).is_none()).then_some(host)
    }

    /// The device that is meant, if we are its guest
    pub(super) fn host_key(&self, id: &str) -> Option<TransportId> {
        let id = id.rsplit(':').next()?.parse::<DeviceId>().ok()?;
        let key = self.passes.hosts.get(&id)?.peer.transport;
        self.host(&key).map(|_| key)
    }

    pub(super) fn may_visit(&self, key: &TransportId, feature: Feature) -> bool {
        self.host(key)
            .is_some_and(|h| h.features.contains(&feature))
    }

    /// Where a host is, and what our own programs hear about it
    pub(super) fn way_to_host(
        &self,
        key: &TransportId,
        feature: Feature,
    ) -> Option<(Places, wire::Peer)> {
        let host = self.host(key).filter(|h| h.features.contains(&feature))?;
        let mut places = host.places.clone();
        if let Some(near) = self.nearby.get(key) {
            places
                .addresses
                .splice(0..0, near.addresses.iter().copied());
        }
        let peer = wire::Peer {
            device: host.peer.device.to_string(),
            name: host.name.clone(),
            group: GUEST.into(),
            feature: feature.name().into(),
            ..wire::Peer::default()
        };
        Some((places, peer))
    }

    // -- Both -------------------------------------------------------------------------------------------------------------------

    pub(super) fn tick_passes(&mut self) {
        let time = now();
        let count = |w: &Work| (w.given.len(), w.visits.len(), w.hosts.len());
        let before = count(&self.passes);
        if self.is_child() {
            for given in std::mem::take(&mut self.passes.given).into_values() {
                self.guests.cancel(given.pass);
            }
        }
        self.passes.given.retain(|_, g| g.until > time);
        self.passes.hosts.retain(|_, h| h.until > time);
        self.passes
            .visits
            .retain(|_, v| v.result.is_none() || v.since.elapsed() < AFTER);
        let slow = self
            .passes
            .visits
            .iter()
            .filter(|(_, v)| v.result.is_none() && v.since.elapsed() > PATIENCE);
        for number in slow.map(|(n, _)| *n).collect::<Vec<_>>() {
            self.visit_failed(number, "offline");
        }
        if count(&self.passes) != before {
            self.dirty.shown = true;
            self.dirty.network = true;
        }
        self.close_guests();
    }

    pub(super) fn pass_objects(&self, all: &mut All) {
        for (number, given) in &self.passes.given {
            let props = vec![
                val("purpose", GUEST),
                val("way", "text"),
                val("state", "waiting"),
                val("features", names(given.features.iter().copied())),
                val("text", given.text.clone()),
                val("until", given.until.to_string()),
            ];
            all.insert(format!("i{number}"), ("link-invite", props));
        }
        for (number, visit) in &self.passes.visits {
            let state = match &visit.result {
                None => "waiting",
                Some(Ok(_)) => "done",
                Some(Err(_)) => "failed",
            };
            let mut props = vec![
                val("purpose", GUEST),
                val("way", "text"),
                val("state", state),
            ];
            match &visit.result {
                Some(Ok(name)) => props.push(val("name", name.clone())),
                Some(Err(why)) => props.push(val("error", why.clone())),
                None => {}
            }
            all.insert(format!("i{number}"), ("link-invite", props));
        }
        for (id, host) in &self.passes.hosts {
            if self.host(&host.peer.transport).is_none() {
                continue;
            }
            let props = vec![
                val("name", host.name.clone()),
                val("kind", host.kind.clone()),
                // Nobody stays connected with it.
                val("state", "online"),
                flag("guest"),
                val("may", names(host.features.iter().copied())),
                val("services", host.services.join(" ")),
                val("until", host.until.to_string()),
            ];
            all.insert(id.to_string(), ("linked-device", props));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_a_pass() {
        assert!(is_pass("byo-guest1:abc") && is_pass("BYO-GUEST1:ABC"));
        assert!(!is_pass("byo1:abc") && !is_pass("") && !is_pass("ä"));
        assert_eq!(names([Feature::Play, Feature::Print]), "play print");
    }

    #[test]
    fn numbers() {
        assert_eq!(number_of(&[val("invite", "devices:i12")]), Some(12));
        assert_eq!(number_of(&[val("invite", "12")]), None);
    }
}
