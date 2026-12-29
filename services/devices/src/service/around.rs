//! Sending something to someone nearby who isn't a contact, and “Receive from Anyone Nearby”. `byo-transfer` shows the same digits on
//! both devices, and asks. Here, it is only about who gets that far: anyone in the same network, while someone wants that, and
//! only for sending.

use byo::Prop;
use byo_kit::out::val;
use byo_kit::props::number;
use byo_link::frame::{Header, PAIR, Refusal};
use byo_link::grants::{Answer, Feature};
use byo_link::{TransportId, plain_name};
use byo_peers::wire;
use serde_json::Value;

use super::Service;
use super::pair::near_id;
use super::streams::{OBJECTS, Stream, What};
use crate::clock;
use crate::net::{Held, Verdict};

const PREFIX: &str = "near-";
const GROUP: &str = "nearby";
/// How the sender calls itself, in the arguments of the header
const NAME: &str = "nearby-name";
/// In seconds
const LONGEST: f64 = 600.0;

impl Service {
    pub(super) fn receive_nearby(&mut self, props: &[Prop]) -> Result<Vec<Prop>, &'static str> {
        if !self.is_ready() || self.kept.is_paused {
            return Err("not-ready");
        }
        let seconds = number(props, "seconds")
            .unwrap_or(LONGEST)
            .clamp(0.0, LONGEST) as u64;
        // Whom a child gets something from is up to the adults.
        if seconds > 0 && self.is_child() {
            return Err("not-allowed");
        }
        match seconds {
            0 => self.guests.close(),
            _ => self.guests.open(seconds, clock::for_grants()),
        }
        self.tick_around();
        Ok(self
            .receiving
            .map(|r| val("until", r.to_string()))
            .into_iter()
            .collect())
    }

    pub(super) fn tick_around(&mut self) {
        let is_on = self.is_ready() && !self.kept.is_paused && !self.is_child();
        if !is_on {
            self.guests.close();
        }
        self.tick_passes();
        let until = self.guests.open_until(clock::for_grants());
        if self.receiving != until {
            self.receiving = until;
            self.dirty.network = true;
            self.dirty.shown = true;
        }
    }

    /// Neither one of ours, nor a contact, nor someone who is blocked
    pub(super) fn is_nobody(&self, key: &TransportId) -> bool {
        let mut persons = self.people.notes.persons().into_iter();
        let is_theirs = persons.any(|p| {
            let log = self.people.log(&p.account);
            log.is_some_and(|l| l.state().by_transport(key).is_some())
        });
        !is_theirs
            && self.peer(key).is_none()
            && !self.is_former(key)
            && *key != self.keys.transport.id()
    }

    /// Who is meant by `near-<key>` or the ID of a device where we are a guest, or nothing if it is another one
    pub(super) fn stranger(
        &self,
        id: &str,
        feature: Feature,
    ) -> Option<Result<TransportId, &'static str>> {
        if let Some(host) = self.host_key(id) {
            return Some(
                self.may_visit(&host, feature)
                    .then_some(host)
                    .ok_or("denied"),
            );
        }
        let key = id
            .rsplit(':')
            .next()?
            .strip_prefix(PREFIX)?
            .parse::<TransportId>();
        if feature != Feature::Send {
            return Some(Err("denied"));
        }
        let key = key.ok().filter(|k| self.can_send_near(k));
        Some(key.ok_or("unknown"))
    }

    pub(super) fn can_send_near(&self, key: &TransportId) -> bool {
        self.nearby.get(key).is_some_and(|n| n.is_receiving) && self.is_nobody(key)
    }

    /// What our own programs hear about someone nearby. The name is only what they say.
    pub(super) fn shown_stranger(&self, key: &TransportId, name: String) -> wire::Peer {
        wire::Peer {
            device: near_id(key),
            name,
            group: GROUP.into(),
            feature: Feature::Send.name().into(),
            ..wire::Peer::default()
        }
    }

    pub(super) fn say_own_name(&self, header: &mut Header) {
        header
            .args
            .insert(NAME.into(), Value::String(self.own_name()));
    }

    /// A guest or someone in our network has opened a stream.
    pub(super) fn stranger_asked(
        &mut self,
        stream: u64,
        key: TransportId,
        header: &Header,
        is_local: bool,
        held: Held,
    ) {
        if header.service == PAIR {
            return self.guest_came(stream, key, held);
        }
        let Some(feature) = header.feature else {
            return held.say(Verdict::No(Refusal::Unknown));
        };
        let peer = self.strangers.get(&key);
        // The network has looked where they are, and `byo-transfer` has people compare the digits.
        let answer = peer.map(|p| {
            self.guests
                .answer(p, feature, is_local, clock::for_grants())
        });
        let is_guest = peer.is_some_and(|p| self.is_guest(p, feature));
        let is_allowed = header.service != OBJECTS
            && !self.is_child()
            && self.is_nobody(&key)
            && !self.kept.is_paused
            && answer.is_some_and(|a| a != Answer::Never);
        if !is_allowed {
            return held.say(Verdict::No(Refusal::Denied));
        }
        let service = &header.service;
        let is_there = self.serving.contains(service)
            && self
                .served
                .get(service)
                .is_some_and(|f| f.contains(&feature));
        if !is_there {
            return held.say(Verdict::No(Refusal::Unknown));
        }
        let name = header
            .args
            .get(NAME)
            .and_then(Value::as_str)
            .map(plain_name)
            .unwrap_or_default();
        let mut shown = match is_guest {
            true => self.shown_guest(&key, name, feature),
            false => self.shown_stranger(&key, name),
        };
        shown.ask = answer == Some(Answer::Ask);
        held.say(Verdict::Give {
            service: service.clone(),
            peer: shown,
        });
        let what = What::Near { feature, is_guest };
        self.streams.insert(
            stream,
            Stream {
                peer: key,
                held,
                what,
            },
        );
    }
}
