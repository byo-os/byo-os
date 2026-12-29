//! Texts for someone who comes to a device once, such as a guest or a device that is set up: where it is, and a secret that shows that they have
//! read it. They never lead into an account, and `pairing` doesn't take them.

pub mod enroll;
pub mod guest;

use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::channel::Peer;
use crate::keys::DeviceKeys;
use crate::pairing::{Meeting, with_check, without};
use crate::wire::{Reader, Writer};
use crate::{DeviceId, Error, Result, TransportId, base64ed, random};

/// After so many wrong ones, a text is void. Nobody can guess 16 bytes, so somebody is trying something else.
const MOST_WRONG: u32 = 10;

/// Which kind of text it is. It is a part of the proof, too.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Guest,
    Setup,
}

impl Kind {
    fn front(self) -> &'static str {
        match self {
            Kind::Guest => "byo-guest1:",
            Kind::Setup => "byo-setup1:",
        }
    }
}

/// Shows that someone has the text. It only works on the connection between these two devices.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Proof(#[serde(with = "base64ed")] Vec<u8>);

#[derive(Clone)]
struct Secret(Zeroizing<[u8; 16]>);

impl Secret {
    fn new() -> Secret {
        Secret(Zeroizing::new(random()))
    }

    fn proof(
        &self,
        kind: Kind,
        host: (&DeviceId, &TransportId),
        visitor: (&DeviceId, &TransportId),
    ) -> blake3::Hash {
        let key = Zeroizing::new(blake3::derive_key(
            "byo-link proof of a visitor v1",
            &self.0[..],
        ));
        let mut said = Writer::default();
        said.bytes(kind.front().as_bytes());
        for part in [&host.0.0, &host.1.0, &visitor.0.0, &visitor.1.0] {
            said.raw(part);
        }
        blake3::keyed_hash(&key, &said.0)
    }

    /// For the one who has read the text, once the connection shows who is there.
    fn show(&self, kind: Kind, me: &DeviceKeys, host: &Peer) -> Proof {
        let proof = self.proof(
            kind,
            (&host.device, &host.transport),
            (&me.id(), &me.transport.id()),
        );
        Proof(proof.as_bytes().to_vec())
    }

    /// `blake3::Hash` compares in constant time.
    fn is_shown(&self, kind: Kind, me: &DeviceKeys, visitor: &Peer, proof: &Proof) -> bool {
        let expected = self.proof(
            kind,
            (&me.id(), &me.transport.id()),
            (&visitor.device, &visitor.transport),
        );
        <[u8; 32]>::try_from(&proof.0[..])
            .is_ok_and(|proof| blake3::Hash::from_bytes(proof) == expected)
    }
}

/// `more` is what else is in the text.
fn text(kind: Kind, secret: &Secret, until: u64, meeting: &Meeting, more: &[u8]) -> String {
    let mut to = Writer::default();
    to.raw(&secret.0[..]);
    to.u64(until);
    to.bytes(more);
    meeting.write(&mut to);
    format!("{}{}", kind.front(), with_check(&to.0))
}

fn read(kind: Kind, text: &str, now: u64) -> Result<(Secret, u64, Vec<u8>, Meeting)> {
    let bytes = without(kind.front(), text).ok_or(Error::NotAnInvitation)?;
    let mut from = Reader::new(&bytes, "an invitation");
    let secret = Secret(Zeroizing::new(from.array()?));
    let until = from.u64()?;
    let more = from.bytes(256)?.to_vec();
    let meeting = Meeting::read(&mut from)?;
    from.end()?;
    if now >= until {
        return Err(Error::Expired);
    }
    Ok((secret, until, more, meeting))
}

fn is_there(meeting: &Meeting, peer: &Peer) -> Result<()> {
    if (meeting.device, meeting.key) == (peer.device, peer.transport) {
        Ok(())
    } else {
        Err(Error::WrongPeer)
    }
}
