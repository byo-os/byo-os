//! Sending to someone nearby who isn't a contact. Nothing says whose key the other side has, so both show the same digits,
//! and people compare them. The sender says first what it can't change later, or someone in between could try random
//! numbers until the digits are the same on both sides.

use crate::door::Peer;

/// What the IDs of devices begin with that are only nearby. The rest is their key.
pub const NEAR: &str = "near-";
/// The group of a [`Peer`] like that
pub const GROUP: &str = "nearby";
/// The group of one that has a guest pass. `byo-devices` knows its key from that, so there is nothing to compare.
pub const GUEST: &str = "guest";

pub fn is_near(device: &str) -> bool {
    device.starts_with(NEAR)
}

pub fn is_stranger(peer: &Peer) -> bool {
    // Guests have an ID with their key, too.
    !is_guest(peer) && (peer.group == GROUP || is_near(&peer.device))
}

pub fn is_guest(peer: &Peer) -> bool {
    peer.group == GUEST
}

/// Whatever else it says about itself, nobody here knows it.
pub fn unknown(peer: &Peer, group: &str) -> Peer {
    Peer {
        own: false,
        person: String::new(),
        person_name: String::new(),
        group: group.into(),
        ..peer.clone()
    }
}

pub fn secret() -> String {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).expect("the system has random numbers");
    blake3::Hash::from_bytes(bytes).to_hex().to_string()
}

/// Whether something from the other side can be a secret or a promise
pub fn is_secret(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn hash(what: &str, parts: &[&str]) -> blake3::Hash {
    let mut hasher = blake3::Hasher::new_derive_key(what);
    for part in parts {
        hasher.update(&(part.len() as u64).to_be_bytes());
        hasher.update(part.as_bytes());
    }
    hasher.finalize()
}

/// What the sender says before it knows the secret of the other side
pub fn promise(sender: &str, receiver: &str, secret: &str) -> String {
    let hash = hash("byo-transfer nearby promise 1", &[sender, receiver, secret]);
    hash.to_hex().to_string()
}

/// The digits that both show. Each gives its own ID and that of whom it is connected to.
pub fn digits(sender: &str, receiver: &str, secrets: (&str, &str)) -> String {
    let parts = [sender, receiver, secrets.0, secrets.1];
    let hash = hash("byo-transfer nearby digits 1", &parts);
    let [a, b, c, d, e, f, g, h, ..] = *hash.as_bytes();
    let number = u64::from_be_bytes([a, b, c, d, e, f, g, h]) % 1_000_000;
    format!("{:03} {:03}", number / 1000, number % 1000)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_get_the_same() {
        let (one, two) = (secret(), secret());
        assert!(is_secret(&one) && one != two);
        assert!(!is_secret("a") && !is_secret(&one.to_uppercase().replace('0', "G")));
        let shown = digits("near-a", "near-b", (&one, &two));
        assert_eq!(shown.len(), 7);
        assert_eq!(shown, digits("near-a", "near-b", (&one, &two)));
        // Someone in between has other keys on both sides.
        let others = [
            digits("near-a", "near-x", (&one, &two)),
            digits("near-x", "near-b", (&one, &two)),
            digits("near-b", "near-a", (&one, &two)),
        ];
        assert!(others.iter().any(|o| *o != shown));
        assert_ne!(
            promise("near-a", "near-b", &one),
            promise("near-a", "near-x", &one)
        );
    }
}
