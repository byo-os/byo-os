//! Guests: people who may use a few things on this device for a while, without becoming a contact. After a restart, there are none.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use super::{Kind, MOST_WRONG, Proof, Secret, is_there, read, text};
use crate::channel::{Peer, Side};
use crate::grants::{Answer, Feature, Now};
use crate::keys::DeviceKeys;
use crate::pairing::Meeting;
use crate::recover::six_digits;
use crate::wire::Writer;
use crate::{DeviceId, Error, Result, TransportId, base64ed, random};

/// What guests can get.
pub const FEATURES: [Feature; 3] = [Feature::Play, Feature::Print, Feature::Send];
/// How long anyone nearby can send something, in seconds.
pub const LONGEST_NEARBY: u64 = 10 * 60;
const MOST_PASSES: usize = 20;
/// How many devices can use one pass, such as a QR code on the screen of a meeting room.
pub const MOST_DEVICES: usize = 50;
const DAY: i64 = 86_400;

struct Pass {
    number: u32,
    features: BTreeSet<Feature>,
    since: u64,
    until: u64,
    secret: Secret,
    most: usize,
    devices: Vec<(DeviceId, TransportId)>,
    wrong: u32,
}

impl Pass {
    fn is_valid(&self, now: Now) -> bool {
        now.time >= self.since && now.time < self.until
    }
}

/// What a guest gets.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Welcome {
    pub features: BTreeSet<Feature>,
    /// Seconds since 1970.
    pub until: u64,
}

#[derive(Default)]
pub struct Guests {
    passes: Vec<Pass>,
    made: u32,
    /// Since when and until when anyone nearby can send something.
    nearby: Option<(u64, u64)>,
}

/// The last moment of a pass: the end of tomorrow where this device is.
pub fn latest(now: Now) -> u64 {
    end_of_day(now, 1)
}

fn end_of_day(now: Now, more: i64) -> u64 {
    let offset = i64::from(now.offset);
    let local = i64::try_from(now.time)
        .unwrap_or(i64::MAX - DAY * 4)
        .saturating_add(offset);
    let end = (local.div_euclid(DAY) + 1 + more)
        .saturating_mul(DAY)
        .saturating_sub(offset);
    u64::try_from(end).unwrap_or(0)
}

impl Guests {
    /// Gives the number of the pass, and the text for a QR code. Without `until`, it is for today. `most` is how many devices can use it.
    pub fn invite(
        &mut self,
        features: &[Feature],
        until: Option<u64>,
        most: usize,
        meeting: &Meeting,
        now: Now,
    ) -> Result<(u32, String)> {
        if features.is_empty() || !features.iter().all(|feature| FEATURES.contains(feature)) {
            return Err(Error::NotAllowed(
                "guests can only play, print or send something",
            ));
        }
        let until = until.unwrap_or_else(|| end_of_day(now, 0));
        if until <= now.time || until > latest(now) {
            return Err(Error::NotAllowed(
                "a guest pass ends tomorrow at the latest",
            ));
        }
        self.passes.retain(|pass| pass.is_valid(now));
        if self.passes.len() >= MOST_PASSES {
            return Err(Error::Full);
        }
        let (secret, number) = (Secret::new(), self.made);
        self.made = self.made.wrapping_add(1);
        let shown = text(Kind::Guest, &secret, until, meeting, &[]);
        self.passes.push(Pass {
            number,
            features: features.iter().copied().collect(),
            since: now.time,
            until,
            secret,
            most: most.clamp(1, MOST_DEVICES),
            devices: Vec::new(),
            wrong: 0,
        });
        Ok((number, shown))
    }

    /// Whoever is there now can't do anything any more.
    pub fn cancel(&mut self, number: u32) {
        self.passes.retain(|pass| pass.number != number);
    }

    /// Someone says that they have read a text. The same device can do that again, such as after its connection was lost.
    pub fn enter(
        &mut self,
        me: &DeviceKeys,
        peer: &Peer,
        proof: &Proof,
        now: Now,
    ) -> Result<Welcome> {
        let found = self
            .passes
            .iter_mut()
            .find(|pass| pass.secret.is_shown(Kind::Guest, me, peer, proof));
        let Some(pass) = found else {
            for pass in &mut self.passes {
                pass.wrong += 1;
            }
            // Whoever has got in already can stay.
            self.passes
                .retain(|pass| pass.wrong < MOST_WRONG || !pass.devices.is_empty());
            return Err(Error::WrongCode);
        };
        if !pass.is_valid(now) {
            return Err(Error::Expired);
        }
        let device = (peer.device, peer.transport);
        if !pass.devices.contains(&device) {
            if pass.devices.len() >= pass.most {
                return Err(Error::Used);
            }
            pass.devices.push(device);
        }
        Ok(Welcome {
            features: pass.features.clone(),
            until: pass.until,
        })
    }

    /// “Receive from Anyone Nearby”.
    pub fn open(&mut self, seconds: u64, now: Now) {
        self.nearby = Some((
            now.time,
            now.time.saturating_add(seconds.min(LONGEST_NEARBY)),
        ));
    }

    pub fn close(&mut self) {
        self.nearby = None;
    }

    pub fn open_until(&self, now: Now) -> Option<u64> {
        self.nearby
            .filter(|(since, until)| now.time >= *since && now.time < *until)
            .map(|(_, until)| until)
    }

    /// For someone who is neither one of us nor a contact. What they send is always asked about, as it could be anything. `is_near`: they are in the
    /// same network, and both have seen the same digits (see `Digits`).
    pub fn answer(&self, peer: &Peer, feature: Feature, is_near: bool, now: Now) -> Answer {
        let is_guest = self.passes.iter().any(|pass| {
            pass.is_valid(now)
                && pass.features.contains(&feature)
                && pass.devices.contains(&(peer.device, peer.transport))
        });
        let is_open = feature == Feature::Send && is_near && self.open_until(now).is_some();
        match feature {
            Feature::Send if is_guest || is_open => Answer::Ask,
            _ if is_guest => Answer::Always,
            _ => Answer::Never,
        }
    }

    /// When something ends next.
    pub fn next(&self, now: Now) -> Option<u64> {
        let passes = self
            .passes
            .iter()
            .filter(|pass| pass.is_valid(now))
            .map(|pass| pass.until);
        passes.chain(self.open_until(now)).min()
    }
}

/// A text that someone has read.
pub struct GuestTicket {
    secret: Secret,
    pub until: u64,
    pub meeting: Meeting,
}

impl GuestTicket {
    pub fn parse(read_text: &str, now: Now) -> Result<GuestTicket> {
        let (secret, until, _, meeting) = read(Kind::Guest, read_text, now.time)?;
        Ok(GuestTicket {
            secret,
            until,
            meeting,
        })
    }

    /// To be sent once the connection has shown who is there.
    pub fn proof(&self, me: &DeviceKeys, host: &Peer) -> Result<Proof> {
        is_there(&self.meeting, host)?;
        Ok(self.secret.show(Kind::Guest, me, host))
    }
}

/// Six digits that both devices show, so that people see that there is nobody in between. Each side is bound to its part before it knows that of the
/// other one, so nobody can look for keys with which the digits come out the same.
pub struct Digits {
    side: Side,
    own: [u8; 32],
    ids: Vec<u8>,
    /// Of the one that has dialed.
    promise: Option<[u8; 32]>,
    is_done: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
enum Frame {
    Promise {
        #[serde(with = "base64ed")]
        hash: Vec<u8>,
    },
    Part {
        #[serde(with = "base64ed")]
        part: Vec<u8>,
    },
}

/// What to do after a frame.
#[derive(Debug, PartialEq, Eq)]
pub struct Step {
    pub send: Option<Vec<u8>>,
    /// To be shown, once they are known.
    pub digits: Option<String>,
}

fn promise(part: &[u8; 32], ids: &[u8]) -> [u8; 32] {
    *blake3::Hasher::new_derive_key("byo-link promise of digits v1")
        .update(part)
        .update(ids)
        .finalize()
        .as_bytes()
}

impl Digits {
    /// The side that has dialed sends the frame that comes with it.
    pub fn new(me: &DeviceKeys, side: Side, peer: &Peer) -> Result<(Digits, Option<Vec<u8>>)> {
        let (mine, theirs) = ((me.id(), me.transport.id()), (peer.device, peer.transport));
        let (first, second) = if side == Side::Dialed {
            (mine, theirs)
        } else {
            (theirs, mine)
        };
        let mut ids = Writer::default();
        for part in [&first.0.0, &first.1.0, &second.0.0, &second.1.0] {
            ids.raw(part);
        }
        let digits = Digits {
            side,
            own: random(),
            ids: ids.0,
            promise: None,
            is_done: false,
        };
        let frame = match side {
            Side::Dialed => Some(json(&Frame::Promise {
                hash: promise(&digits.own, &digits.ids).to_vec(),
            })?),
            Side::Accepted => None,
        };
        Ok((digits, frame))
    }

    pub fn message(&mut self, frame: &[u8]) -> Result<Step> {
        if frame.len() > 1024 {
            return Err(Error::TooLarge);
        }
        if std::mem::replace(&mut self.is_done, true) {
            return Err(Error::Unexpected);
        }
        let frame: Frame = serde_json::from_slice(frame).map_err(|_| Error::Malformed("digits"))?;
        let bytes =
            |bytes: Vec<u8>| <[u8; 32]>::try_from(bytes).map_err(|_| Error::Malformed("digits"));
        let own = || {
            json(&Frame::Part {
                part: self.own.to_vec(),
            })
        };
        match (self.side, frame, self.promise) {
            (Side::Accepted, Frame::Promise { hash }, None) => {
                let step = Step {
                    send: Some(own()?),
                    digits: None,
                };
                (self.promise, self.is_done) = (Some(bytes(hash)?), false);
                Ok(step)
            }
            (Side::Accepted, Frame::Part { part }, Some(promised)) => {
                let part = bytes(part)?;
                if promise(&part, &self.ids) != promised {
                    return Err(Error::Signature);
                }
                Ok(Step {
                    send: None,
                    digits: Some(self.digits(&part, &self.own)),
                })
            }
            (Side::Dialed, Frame::Part { part }, _) => {
                let part = bytes(part)?;
                Ok(Step {
                    send: Some(own()?),
                    digits: Some(self.digits(&self.own, &part)),
                })
            }
            _ => Err(Error::Unexpected),
        }
    }

    fn digits(&self, first: &[u8; 32], second: &[u8; 32]) -> String {
        let mut hasher = blake3::Hasher::new_derive_key("byo-link digits for someone nearby v1");
        hasher.update(first).update(second).update(&self.ids);
        six_digits(&hasher.finalize())
    }
}

fn json(frame: &Frame) -> Result<Vec<u8>> {
    serde_json::to_vec(frame).map_err(|_| Error::Unexpected)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::channel::peer_of;
    use crate::pairing::{Origin, Purpose, Ticket};

    /// 2027-01-15, 8:00 UTC, and 9:00 here.
    const NOW: Now = Now {
        time: 1_800_000_000,
        offset: 3600,
    };

    fn at(more: u64) -> Now {
        Now {
            time: NOW.time + more,
            ..NOW
        }
    }

    fn meeting(keys: &DeviceKeys) -> Meeting {
        Meeting {
            key: keys.transport.id(),
            device: keys.id(),
            relay: None,
            addresses: Vec::new(),
        }
    }

    #[test]
    fn a_pass() {
        let (host, sam, eve) = (
            DeviceKeys::generate(),
            DeviceKeys::generate(),
            DeviceKeys::generate(),
        );
        let mut guests = Guests::default();
        let (number, text) = guests
            .invite(
                &[Feature::Play, Feature::Send],
                None,
                1,
                &meeting(&host),
                NOW,
            )
            .unwrap();
        // It isn't one for connecting.
        assert!(Ticket::parse(&text, Purpose::Person, Origin::Scanned).is_err());
        let ticket = GuestTicket::parse(&text.to_uppercase(), NOW).unwrap();
        assert_eq!(ticket.until, NOW.time + 15 * 3600);
        assert_eq!(ticket.proof(&sam, &peer_of(&eve)), Err(Error::WrongPeer));
        let proof = ticket.proof(&sam, &peer_of(&host)).unwrap();
        let answer = |guests: &Guests, keys: &DeviceKeys, feature, now| {
            guests.answer(&peer_of(keys), feature, false, now)
        };
        assert_eq!(answer(&guests, &sam, Feature::Play, NOW), Answer::Never);
        // Someone else can't use what they have seen.
        assert_eq!(
            guests.enter(&host, &peer_of(&eve), &proof, NOW),
            Err(Error::WrongCode)
        );
        let welcome = guests.enter(&host, &peer_of(&sam), &proof, NOW).unwrap();
        assert_eq!(welcome.features.len(), 2);
        guests.enter(&host, &peer_of(&sam), &proof, NOW).unwrap();
        let second = ticket.proof(&eve, &peer_of(&host)).unwrap();
        assert_eq!(
            guests.enter(&host, &peer_of(&eve), &second, NOW),
            Err(Error::Used)
        );
        assert_eq!(
            answer(&guests, &sam, Feature::Play, at(100)),
            Answer::Always
        );
        assert_eq!(answer(&guests, &sam, Feature::Send, at(100)), Answer::Ask);
        for feature in Feature::ALL
            .iter()
            .filter(|feature| !welcome.features.contains(*feature))
        {
            assert_eq!(answer(&guests, &sam, *feature, NOW), Answer::Never);
        }
        assert_eq!(answer(&guests, &eve, Feature::Play, NOW), Answer::Never);
        assert_eq!(
            answer(&guests, &sam, Feature::Play, at(15 * 3600)),
            Answer::Never
        );
        assert_eq!(
            answer(
                &guests,
                &sam,
                Feature::Play,
                Now {
                    time: NOW.time - 1,
                    ..NOW
                }
            ),
            Answer::Never
        );
        guests.cancel(number);
        assert_eq!(answer(&guests, &sam, Feature::Play, NOW), Answer::Never);
    }

    #[test]
    fn what_a_pass_can_not_be() {
        let host = DeviceKeys::generate();
        let mut guests = Guests::default();
        let mut invite = |features: &[Feature], until| {
            guests
                .invite(features, Some(until), 1, &meeting(&host), NOW)
                .map(|_| ())
        };
        assert_eq!(latest(NOW), NOW.time + 39 * 3600);
        assert_eq!(invite(&[Feature::Print], latest(NOW)), Ok(()));
        assert!(invite(&[Feature::Print], latest(NOW) + 1).is_err());
        assert!(invite(&[Feature::Print], NOW.time).is_err());
        assert!(invite(&[], latest(NOW)).is_err());
        assert!(invite(&[Feature::Print, Feature::Screen], latest(NOW)).is_err());
        let (_, text) = guests
            .invite(&[Feature::Print], None, 1, &meeting(&host), NOW)
            .unwrap();
        assert!(matches!(
            GuestTicket::parse(&text, at(40 * 3600)),
            Err(Error::Expired)
        ));
        assert!(matches!(
            GuestTicket::parse(&text[..text.len() - 1], NOW),
            Err(Error::NotAnInvitation)
        ));
    }

    #[test]
    fn many_wrong_ones() {
        let (host, sam) = (DeviceKeys::generate(), DeviceKeys::generate());
        let mut guests = Guests::default();
        let (_, text) = guests
            .invite(&[Feature::Print], None, 5, &meeting(&host), NOW)
            .unwrap();
        let proof = GuestTicket::parse(&text, NOW)
            .unwrap()
            .proof(&sam, &peer_of(&host))
            .unwrap();
        for number in 0..MOST_WRONG {
            assert!(
                guests
                    .enter(
                        &host,
                        &peer_of(&sam),
                        &Proof(vec![1; number as usize * 8]),
                        NOW
                    )
                    .is_err()
            );
        }
        assert_eq!(
            guests.enter(&host, &peer_of(&sam), &proof, NOW),
            Err(Error::WrongCode)
        );
    }

    #[test]
    fn anyone_nearby() {
        let sam = peer_of(&DeviceKeys::generate());
        let mut guests = Guests::default();
        assert_eq!(guests.answer(&sam, Feature::Send, true, NOW), Answer::Never);
        guests.open(100_000, NOW);
        assert_eq!(
            guests.answer(&sam, Feature::Send, true, at(599)),
            Answer::Ask
        );
        assert_eq!(
            guests.answer(&sam, Feature::Send, false, NOW),
            Answer::Never
        );
        assert_eq!(guests.answer(&sam, Feature::Play, true, NOW), Answer::Never);
        assert_eq!(
            guests.answer(&sam, Feature::Send, true, at(600)),
            Answer::Never
        );
        guests.open(60, NOW);
        guests.close();
        assert_eq!(guests.answer(&sam, Feature::Send, true, NOW), Answer::Never);
    }

    #[test]
    fn the_same_digits() {
        let (one, two, eve) = (
            DeviceKeys::generate(),
            DeviceKeys::generate(),
            DeviceKeys::generate(),
        );
        let run = |second_peer: &DeviceKeys| -> Result<(String, String)> {
            let (mut dialed, first) = Digits::new(&one, Side::Dialed, &peer_of(&two)).unwrap();
            let (mut accepted, none) =
                Digits::new(&two, Side::Accepted, &peer_of(second_peer)).unwrap();
            assert!(none.is_none());
            let part = accepted.message(&first.unwrap())?;
            assert!(part.digits.is_none());
            let done = dialed.message(&part.send.unwrap())?;
            let last = accepted.message(&done.send.unwrap())?;
            assert!(dialed.message(b"{}").is_err() && accepted.message(b"{}").is_err());
            Ok((done.digits.unwrap(), last.digits.unwrap()))
        };
        let (mine, theirs) = run(&one).unwrap();
        assert_eq!(mine, theirs);
        assert_eq!(mine.len(), 6);
        // Someone in between who passes everything on.
        assert_eq!(run(&eve).err(), Some(Error::Signature));
        // Another part than the promised one, or the wrong order.
        let (_, first) = Digits::new(&one, Side::Dialed, &peer_of(&two)).unwrap();
        let (mut accepted, _) = Digits::new(&two, Side::Accepted, &peer_of(&one)).unwrap();
        accepted.message(&first.unwrap()).unwrap();
        let other = json(&Frame::Part { part: vec![1; 32] }).unwrap();
        assert_eq!(accepted.message(&other), Err(Error::Signature));
        assert_eq!(accepted.message(&other), Err(Error::Unexpected));
        let (mut accepted, _) = Digits::new(&two, Side::Accepted, &peer_of(&one)).unwrap();
        assert_eq!(accepted.message(&other), Err(Error::Unexpected));
    }
}
