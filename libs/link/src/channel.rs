//! The first thing on each connection: both sides show who they are. The connection itself only knows an Ed25519 key, which someone with a
//! quantum computer could forge. So both sign a value that only this connection has, with their keys for signing.
//!
//! Each frame is bound to the side that sends it, both keys of the connection and the device, so it can't be sent back, or on to someone else.

use serde::{Deserialize, Serialize};

use crate::keys::{DeviceKeys, SignPublic, Signature};
use crate::wire::Writer;
use crate::{DeviceId, Error, Result, TransportId, base64ed};

/// The label for `export_keying_material`.
pub const EXPORTER: &[u8] = b"EXPORTER-byo-link-channel-v1";

const PURPOSE: &str = "byo-channel-v1";
/// A key and a signature in base64.
const LARGEST: usize = 16 << 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Dialed,
    Accepted,
}

impl Side {
    fn other(self) -> Self {
        match self {
            Side::Dialed => Side::Accepted,
            Side::Accepted => Side::Dialed,
        }
    }
}

/// Who is at the other end, for certain. Whether that device is in an account is up to its log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Peer {
    pub device: DeviceId,
    pub sign: SignPublic,
    pub transport: TransportId,
}

pub struct Channel {
    side: Side,
    secret: [u8; 32],
    own: TransportId,
    own_device: DeviceId,
    peer: TransportId,
}

/// The ID is only what it says if its key was exchanged. The log knows which key belongs to it, see `State::by_peer`.
#[derive(Serialize, Deserialize)]
#[serde(tag = "type", rename = "device")]
struct Frame {
    device: DeviceId,
    key: SignPublic,
    #[serde(with = "base64ed")]
    signature: Vec<u8>,
}

fn signed(
    from: Side,
    secret: &[u8; 32],
    sender: &TransportId,
    receiver: &TransportId,
    device: &DeviceId,
    key: &SignPublic,
) -> Vec<u8> {
    let mut signed = Writer::default();
    signed.u8(match from {
        Side::Dialed => 0,
        Side::Accepted => 1,
    });
    signed.raw(secret);
    signed.raw(&sender.0);
    signed.raw(&receiver.0);
    signed.raw(&device.0);
    // With its suite, so nobody can make the other side believe that it was another one.
    signed.bytes(key.as_bytes());
    signed.0
}

impl Channel {
    /// Also gives the frame to send. `peer` is the key from the handshake, never one that someone has sent.
    pub fn new(
        me: &DeviceKeys,
        side: Side,
        secret: &[u8; 32],
        peer: TransportId,
    ) -> Result<(Channel, Vec<u8>)> {
        let own = me.transport.id();
        if own == peer {
            return Err(Error::WrongPeer);
        }
        let key = me.sign.public().clone();
        let signature = me
            .sign
            .sign(PURPOSE, &signed(side, secret, &own, &peer, &me.id(), &key));
        let frame = Frame {
            device: me.id(),
            key,
            signature: signature.as_bytes().to_vec(),
        };
        let frame = serde_json::to_vec(&frame).map_err(|_| Error::TooLarge)?;
        Ok((
            Channel {
                side,
                secret: *secret,
                own,
                own_device: me.id(),
                peer,
            },
            frame,
        ))
    }

    pub fn message(self, frame: &[u8]) -> Result<Peer> {
        if frame.len() > LARGEST {
            return Err(Error::TooLarge);
        }
        let frame = read(frame)?;
        let signature = Signature::from_bytes(&frame.signature)?;
        let expected = signed(
            self.side.other(),
            &self.secret,
            &self.peer,
            &self.own,
            &frame.device,
            &frame.key,
        );
        if !frame.key.verify(PURPOSE, &expected, &signature) {
            return Err(Error::Signature);
        }
        if frame.device == self.own_device {
            return Err(Error::WrongPeer);
        }
        Ok(Peer {
            device: frame.device,
            sign: frame.key,
            transport: self.peer,
        })
    }
}

/// An unknown suite is an error of its own, which would get lost in one of JSON.
fn read(frame: &[u8]) -> Result<Frame> {
    #[derive(Deserialize)]
    struct Key {
        key: String,
    }
    serde_json::from_slice(frame).map_err(|_| {
        let key = serde_json::from_slice::<Key>(frame)
            .ok()
            .and_then(|frame| base64ed::bytes(&frame.key));
        match key.map(|key| SignPublic::from_bytes(&key)) {
            Some(Err(Error::Suite(suite))) => Error::Suite(suite),
            _ => Error::Malformed("who the other device is"),
        }
    })
}

#[cfg(test)]
pub(crate) fn peer_of(keys: &DeviceKeys) -> Peer {
    Peer {
        device: keys.id(),
        sign: keys.sign.public().clone(),
        transport: keys.transport.id(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::TransportSecret;

    #[test]
    fn both_know_each_other() {
        let (one, two) = (DeviceKeys::generate(), DeviceKeys::generate());
        let secret = [5; 32];
        let (dialed, first) =
            Channel::new(&one, Side::Dialed, &secret, two.transport.id()).unwrap();
        let (accepted, second) =
            Channel::new(&two, Side::Accepted, &secret, one.transport.id()).unwrap();
        assert_eq!(dialed.message(&second).unwrap(), peer_of(&two));
        assert_eq!(accepted.message(&first).unwrap(), peer_of(&one));
    }

    #[test]
    fn only_for_this_connection_and_side() {
        let (one, two, eve) = (
            DeviceKeys::generate(),
            DeviceKeys::generate(),
            DeviceKeys::generate(),
        );
        let secret = [5; 32];
        let accept = |secret: &[u8; 32], peer: TransportId| {
            Channel::new(&two, Side::Accepted, secret, peer).unwrap().0
        };
        let (_, frame) = Channel::new(&one, Side::Dialed, &secret, two.transport.id()).unwrap();
        // Recorded, and sent on another connection.
        assert_eq!(
            accept(&[6; 32], one.transport.id()).message(&frame),
            Err(Error::Signature)
        );
        // Passed on by someone who is in between.
        assert_eq!(
            accept(&secret, eve.transport.id()).message(&frame),
            Err(Error::Signature)
        );
        let (_, for_eve) = Channel::new(&one, Side::Dialed, &secret, eve.transport.id()).unwrap();
        assert_eq!(
            accept(&secret, one.transport.id()).message(&for_eve),
            Err(Error::Signature)
        );
        // From the wrong side, or one's own.
        let (_, wrong_side) =
            Channel::new(&one, Side::Accepted, &secret, two.transport.id()).unwrap();
        assert_eq!(
            accept(&secret, one.transport.id()).message(&wrong_side),
            Err(Error::Signature)
        );
        let (own, echo) = Channel::new(&two, Side::Accepted, &secret, one.transport.id()).unwrap();
        assert!(own.message(&echo).is_err());
        assert!(accept(&secret, one.transport.id()).message(&frame).is_ok());
    }

    /// Someone who has broken Ed25519 has the key of the connection, but not that of the device.
    #[test]
    fn the_key_of_the_connection_is_not_enough() {
        let (one, two) = (DeviceKeys::generate(), DeviceKeys::generate());
        let mut eve = DeviceKeys::generate();
        eve.transport = TransportSecret::from_bytes(&one.transport.to_bytes());
        let secret = [5; 32];
        let accept = || {
            Channel::new(&two, Side::Accepted, &secret, one.transport.id())
                .unwrap()
                .0
        };
        let (_, frame) = Channel::new(&eve, Side::Dialed, &secret, two.transport.id()).unwrap();
        // It is someone, but not one of ours.
        assert_ne!(accept().message(&frame).unwrap().device, one.id());
        let mut claimed: serde_json::Value = serde_json::from_slice(&frame).unwrap();
        claimed["device"] = one.id().to_string().into();
        assert_eq!(
            accept().message(claimed.to_string().as_bytes()),
            Err(Error::Signature)
        );
        claimed["key"] = String::from(one.sign.public().clone()).into();
        assert_eq!(
            accept().message(claimed.to_string().as_bytes()),
            Err(Error::Signature)
        );
    }

    #[test]
    fn strange_frames() {
        let (one, two) = (DeviceKeys::generate(), DeviceKeys::generate());
        let accept = || {
            Channel::new(&two, Side::Accepted, &[5; 32], one.transport.id())
                .unwrap()
                .0
        };
        let (_, frame) = Channel::new(&one, Side::Dialed, &[5; 32], two.transport.id()).unwrap();
        for text in ["", "{}", "[]", "{\"type\":\"device\"}"] {
            assert!(
                matches!(accept().message(text.as_bytes()), Err(Error::Malformed(_))),
                "{text}"
            );
        }
        assert_eq!(
            accept().message(&vec![b' '; LARGEST + 1]),
            Err(Error::TooLarge)
        );
        let mut newer: serde_json::Value = serde_json::from_slice(&frame).unwrap();
        let mut key = one.sign.public().as_bytes().to_vec();
        key[0] = 2;
        newer["key"] = base64ed::text(&key).into();
        assert_eq!(
            accept().message(newer.to_string().as_bytes()),
            Err(Error::Suite(2))
        );
        assert!(Channel::new(&one, Side::Dialed, &[5; 32], one.transport.id()).is_err());
    }
}
