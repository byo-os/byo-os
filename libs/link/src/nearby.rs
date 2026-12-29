//! How devices recognize each other in networks where nobody else should: they send tags that only look the same to those who share a secret,
//! and that change every 15 minutes.

use crate::DeviceId;

/// How long a tag is used, in seconds.
pub const LASTS: u64 = 15 * 60;

/// What `from` sends so that someone who has the same secret knows that it is there. `now` is in seconds since 1970. The secret is one that
/// both devices have made over their connection, and is only for this.
pub fn tag(secret: &[u8; 32], from: &DeviceId, now: u64) -> [u8; 8] {
    tag_of(secret, from, now / LASTS)
}

fn tag_of(secret: &[u8; 32], from: &DeviceId, turn: u64) -> [u8; 8] {
    let key = blake3::derive_key("byo-link tags for devices nearby v1", secret);
    let mut said = [0; 40];
    said[..32].copy_from_slice(&from.0);
    said[32..].copy_from_slice(&turn.to_be_bytes());
    *blake3::keyed_hash(&key, &said)
        .as_bytes()
        .first_chunk()
        .expect("32 are more than 8")
}

/// Whether a tag is from that device. Its clock can be a bit wrong. This only says whom to call: who it is shows in the handshake.
pub fn is_from(tag: &[u8], secret: &[u8; 32], from: &DeviceId, now: u64) -> bool {
    let turn = now / LASTS;
    (turn.saturating_sub(1)..=turn.saturating_add(1)).any(|turn| tag_of(secret, from, turn) == tag)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags() {
        let (secret, one, two) = ([1; 32], DeviceId([2; 32]), DeviceId([3; 32]));
        let now = 1_800_000_000;
        let first = tag(&secret, &one, now);
        assert!(is_from(&first, &secret, &one, now));
        for early in [now - LASTS, now + LASTS] {
            assert!(is_from(&first, &secret, &one, early));
        }
        assert!(!is_from(&first, &secret, &one, now + 2 * LASTS));
        // Nobody can send it back as their own, and others see nothing in it.
        assert!(!is_from(&first, &secret, &two, now));
        assert!(!is_from(&first, &[9; 32], &one, now));
        assert_ne!(first, tag(&secret, &one, now + LASTS));
        assert!(!is_from(&first[..4], &secret, &one, now) && !is_from(&[], &secret, &one, now));
        assert!(!is_from(&first, &secret, &one, 0) && !is_from(&first, &secret, &one, u64::MAX));
    }
}
