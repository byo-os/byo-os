//! The algorithms of suite 1, each an old one and one that a quantum computer can't break either. Only `keys` uses this, and nothing uses
//! one part alone.
//!
//! Signatures are made as in RFC 10073, with labels of our own: `M' = prefix || label || length of context || context || SHA-512(M)`, signed
//! by both. The label is also the context of the new algorithm, so a part of one signature is never good for something else.

use ed25519_dalek::{Signer as _, SigningKey, VerifyingKey};
use getrandom::SysRng;
use getrandom::rand_core::UnwrapErr;
use hkdf::Hkdf;
use ml_dsa::{EncodedVerifyingKey, ExpandedSigningKey, MlDsa87};
use ml_kem::kem::{Decapsulate, Decapsulator, Encapsulate, KeyExport};
use ml_kem::{DecapsulationKey1024, EncapsulationKey1024};
use sha2::{Digest, Sha512};
use sha3::Sha3_256;
use slh_dsa::Shake256s;
use x25519_dalek::{PublicKey, StaticSecret};
use zeroize::Zeroizing;

use crate::random;

pub const SUITE: u8 = 1;

const PREFIX: &[u8] = b"CompositeAlgorithmSignatures2025";
const SIGN_LABEL: &[u8] = b"BYO-MLDSA87-Ed25519-SHA512";
const RECOVERY_LABEL: &[u8] = b"BYO-SLHDSA-SHAKE-256s-Ed25519-SHA512";
const BOX_LABEL: &[u8] = b"BYO-MLKEM1024-X25519-SHA3-256";

const ED_PUBLIC: usize = 32;
const ED_SIGNATURE: usize = 64;
const DSA_PUBLIC: usize = 2592;
const DSA_SIGNATURE: usize = 4627;
const SLH_PUBLIC: usize = 64;
const SLH_SIGNATURE: usize = 29792;
const KEM_PUBLIC: usize = 1568;
const KEM_CIPHERTEXT: usize = 1568;
const X_PUBLIC: usize = 32;

pub const SIGN_PUBLIC: usize = DSA_PUBLIC + ED_PUBLIC;
pub const SIGNATURE: usize = DSA_SIGNATURE + ED_SIGNATURE;
pub const RECOVERY_PUBLIC: usize = SLH_PUBLIC + ED_PUBLIC;
pub const RECOVERY_SIGNATURE: usize = SLH_SIGNATURE + ED_SIGNATURE;
pub const BOX_PUBLIC: usize = KEM_PUBLIC + X_PUBLIC;
pub const CIPHERTEXT: usize = KEM_CIPHERTEXT + X_PUBLIC;

/// Bytes for one part, from the seed of all of them.
pub fn derive<const N: usize>(seed: &[u8; 32], label: &str) -> Zeroizing<[u8; N]> {
    let mut bytes = Zeroizing::new([0; N]);
    Hkdf::<Sha512>::new(Some(b"byo-link seed v1"), seed)
        .expand(label.as_bytes(), &mut bytes[..])
        .expect("less than 16 KB");
    bytes
}

/// None if the context is longer than one byte can say, which no purpose of ours is.
fn composite(label: &[u8], context: &[u8], message: &[u8]) -> Option<Vec<u8>> {
    let mut all = Vec::with_capacity(PREFIX.len() + label.len() + 1 + context.len() + 64);
    all.extend_from_slice(PREFIX);
    all.extend_from_slice(label);
    all.push(u8::try_from(context.len()).ok()?);
    all.extend_from_slice(context);
    all.extend_from_slice(&Sha512::digest(message));
    Some(all)
}

fn ed_verifies(key: &[u8; ED_PUBLIC], message: &[u8], signature: &[u8; ED_SIGNATURE]) -> bool {
    // The strict one also refuses keys for which some signatures fit any message.
    VerifyingKey::from_bytes(key).is_ok_and(|key| {
        key.verify_strict(message, &ed25519_dalek::Signature::from_bytes(signature))
            .is_ok()
    })
}

/// Whether these are the bytes of an Ed25519 key that can be used.
fn ed_is_key(key: &[u8]) -> bool {
    <&[u8; ED_PUBLIC]>::try_from(key)
        .ok()
        .and_then(|key| VerifyingKey::from_bytes(key).ok())
        .is_some_and(|key| !key.is_weak())
}

/// ML-DSA-87 and Ed25519.
pub struct Sign {
    dsa: ml_dsa::SigningKey<MlDsa87>,
    ed: SigningKey,
}

impl Sign {
    pub fn new(seed: &[u8; 32]) -> Self {
        let dsa = derive::<32>(seed, "sign ML-DSA-87");
        Self {
            dsa: ml_dsa::SigningKey::from_seed((&*dsa).into()),
            ed: SigningKey::from_bytes(&derive(seed, "sign Ed25519")),
        }
    }

    pub fn public(&self) -> Vec<u8> {
        let mut public = self.dsa.expanded_key().verifying_key().encode().to_vec();
        public.extend_from_slice(self.ed.verifying_key().as_bytes());
        public
    }

    pub fn sign(&self, context: &[u8], message: &[u8]) -> Vec<u8> {
        let message = composite(SIGN_LABEL, context, message).expect("purposes are short");
        let key: &ExpandedSigningKey<MlDsa87> = self.dsa.expanded_key();
        // It only fails without random numbers, or if hundreds of attempts in a row don't work, which doesn't happen.
        let first = key
            .sign_randomized(&message, SIGN_LABEL, &mut SysRng)
            .expect("the system has random numbers");
        let mut signature = first.encode().to_vec();
        signature.extend_from_slice(&self.ed.sign(&message).to_bytes());
        signature
    }
}

pub fn is_sign_public(public: &[u8]) -> bool {
    public.len() == SIGN_PUBLIC && ed_is_key(&public[DSA_PUBLIC..])
}

/// Both parts have to be right.
pub fn verify(public: &[u8], context: &[u8], message: &[u8], signature: &[u8]) -> bool {
    let check = || {
        let (dsa, ed) = public.split_at_checked(DSA_PUBLIC)?;
        let (first, second) = signature.split_at_checked(DSA_SIGNATURE)?;
        let message = composite(SIGN_LABEL, context, message)?;
        if !ed_verifies(ed.try_into().ok()?, &message, second.try_into().ok()?) {
            return Some(false);
        }
        let dsa = ml_dsa::VerifyingKey::<MlDsa87>::decode(
            &EncodedVerifyingKey::<MlDsa87>::try_from(dsa).ok()?,
        );
        let first = ml_dsa::Signature::<MlDsa87>::try_from(first).ok()?;
        Some(dsa.verify_with_context(&message, SIGN_LABEL, &first))
    };
    check().unwrap_or(false)
}

/// SLH-DSA-SHAKE-256s and Ed25519. Slow, but it only relies on a hash.
pub struct Recovery {
    slh: slh_dsa::SigningKey<Shake256s>,
    ed: SigningKey,
}

impl Recovery {
    pub fn new(seed: &[u8; 32]) -> Self {
        let parts = derive::<96>(seed, "recovery SLH-DSA-SHAKE-256s");
        Self {
            slh: slh_dsa::SigningKey::slh_keygen_internal(
                &parts[..32],
                &parts[32..64],
                &parts[64..],
            ),
            ed: SigningKey::from_bytes(&derive(seed, "recovery Ed25519")),
        }
    }

    pub fn public(&self) -> Vec<u8> {
        let slh: &slh_dsa::VerifyingKey<Shake256s> = self.slh.as_ref();
        let mut public = slh.to_bytes().to_vec();
        public.extend_from_slice(self.ed.verifying_key().as_bytes());
        public
    }

    pub fn sign(&self, context: &[u8], message: &[u8]) -> Vec<u8> {
        let message = composite(RECOVERY_LABEL, context, message).expect("purposes are short");
        let first = self
            .slh
            .try_sign_with_context(&message, RECOVERY_LABEL, Some(&random::<32>()))
            .expect("the label is short");
        let mut signature = first.to_vec();
        signature.extend_from_slice(&self.ed.sign(&message).to_bytes());
        signature
    }
}

pub fn is_recovery_public(public: &[u8]) -> bool {
    public.len() == RECOVERY_PUBLIC && ed_is_key(&public[SLH_PUBLIC..])
}

pub fn verify_recovery(public: &[u8], context: &[u8], message: &[u8], signature: &[u8]) -> bool {
    let check = || {
        let (slh, ed) = public.split_at_checked(SLH_PUBLIC)?;
        let (first, second) = signature.split_at_checked(SLH_SIGNATURE)?;
        let message = composite(RECOVERY_LABEL, context, message)?;
        if !ed_verifies(ed.try_into().ok()?, &message, second.try_into().ok()?) {
            return Some(false);
        }
        let slh = slh_dsa::VerifyingKey::<Shake256s>::try_from(slh).ok()?;
        let first = slh_dsa::Signature::<Shake256s>::try_from(first).ok()?;
        Some(
            slh.try_verify_with_context(&message, RECOVERY_LABEL, &first)
                .is_ok(),
        )
    };
    check().unwrap_or(false)
}

/// ML-KEM-1024 and X25519.
pub struct Box {
    kem: DecapsulationKey1024,
    x: StaticSecret,
    public: Vec<u8>,
}

impl Box {
    pub fn new(seed: &[u8; 32]) -> Self {
        let kem = derive::<64>(seed, "box ML-KEM-1024");
        let kem = DecapsulationKey1024::from_seed((*kem).into());
        let x = StaticSecret::from(*derive::<32>(seed, "box X25519"));
        let mut public = Decapsulator::encapsulation_key(&kem).to_bytes().to_vec();
        public.extend_from_slice(PublicKey::from(&x).as_bytes());
        Self { kem, x, public }
    }

    pub fn public(&self) -> &[u8] {
        &self.public
    }

    /// The secret that `encapsulate` gave with this ciphertext. If the ciphertext was changed, it is another one, or none.
    pub fn decapsulate(&self, ciphertext: &[u8]) -> Option<Zeroizing<[u8; 32]>> {
        let (kem, x) = ciphertext.split_at_checked(KEM_CIPHERTEXT)?;
        let x = PublicKey::from(<[u8; X_PUBLIC]>::try_from(x).ok()?);
        let one = Zeroizing::new(<[u8; 32]>::from(self.kem.decapsulate_slice(kem).ok()?));
        let two = self.x.diffie_hellman(&x);
        two.was_contributory()
            .then(|| combine(&one, two.as_bytes(), ciphertext, &self.public))
    }
}

/// Both ciphertexts and public keys are in it, always with the same length, so there is only one way to read what is hashed.
fn combine(
    one: &[u8; 32],
    two: &[u8; 32],
    ciphertext: &[u8],
    public: &[u8],
) -> Zeroizing<[u8; 32]> {
    let mut hash = Sha3_256::new();
    for part in [&one[..], two, ciphertext, public, BOX_LABEL] {
        Digest::update(&mut hash, part);
    }
    Zeroizing::new(hash.finalize().into())
}

fn kem_public(public: &[u8]) -> Option<EncapsulationKey1024> {
    EncapsulationKey1024::new(&ml_kem::Key::<EncapsulationKey1024>::try_from(public).ok()?).ok()
}

pub fn is_box_public(public: &[u8]) -> bool {
    public.len() == BOX_PUBLIC && kem_public(&public[..KEM_PUBLIC]).is_some()
}

/// A new secret that only the owner of the key can get from the ciphertext.
pub fn encapsulate(public: &[u8]) -> Option<(Vec<u8>, Zeroizing<[u8; 32]>)> {
    let (kem, x) = public.split_at_checked(KEM_PUBLIC)?;
    let x = PublicKey::from(<[u8; X_PUBLIC]>::try_from(x).ok()?);
    let (ciphertext, one) = kem_public(kem)?.encapsulate_with_rng(&mut UnwrapErr(SysRng));
    let one = Zeroizing::new(<[u8; 32]>::from(one));
    let secret = StaticSecret::from(random::<32>());
    let two = secret.diffie_hellman(&x);
    // Some keys give the same result for everyone.
    if !two.was_contributory() {
        return None;
    }
    let mut ciphertext = ciphertext.to_vec();
    ciphertext.extend_from_slice(PublicKey::from(&secret).as_bytes());
    let secret = combine(&one, two.as_bytes(), &ciphertext, public);
    Some((ciphertext, secret))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// If one of these changes, nobody can get at their account any more. They are BLAKE3 hashes of the public keys of a seed of sevens.
    #[test]
    fn keys_from_a_seed_stay_the_same() {
        let seed = [7; 32];
        let made = [
            Sign::new(&seed).public(),
            Recovery::new(&seed).public(),
            Box::new(&seed).public().to_vec(),
        ]
        .map(|key| blake3::hash(&key).to_hex().to_string());
        assert_eq!(made, KEYS_OF_SEVENS.map(str::to_owned));
    }

    const KEYS_OF_SEVENS: [&str; 3] = [
        "06d5bc8cb5668909219575e29c021e2015915cfa6c615e053ce5f023c02b8196",
        "37ac76824d898a217c114783f2e16060fa990a1eb9599dff7af1372563750528",
        "725b2c0faf5bacc987b6bb12d5618fe878fa2f01ba001b245c86258099462126",
    ];

    /// What is signed, written out by hand.
    #[test]
    fn what_is_signed() {
        let mut expected =
            b"CompositeAlgorithmSignatures2025BYO-MLDSA87-Ed25519-SHA512\x04test".to_vec();
        expected.extend_from_slice(&Sha512::digest(b"hello"));
        assert_eq!(composite(SIGN_LABEL, b"test", b"hello").unwrap(), expected);
        assert_eq!(composite(SIGN_LABEL, &[0; 256], b"hello"), None);
    }

    #[test]
    fn both_parts_of_a_signature_count() {
        let (key, other) = (Sign::new(&[1; 32]), Sign::new(&[2; 32]));
        let public = key.public();
        assert!(is_sign_public(&public));
        let one = key.sign(b"test", b"one");
        let two = key.sign(b"test", b"two");
        assert_eq!((public.len(), one.len()), (SIGN_PUBLIC, SIGNATURE));
        assert!(verify(&public, b"test", b"one", &one) && verify(&public, b"test", b"two", &two));
        assert_ne!(
            key.sign(b"test", b"one"),
            one,
            "with new random numbers each time"
        );
        assert!(
            !verify(&public, b"test", b"two", &one) && !verify(&public, b"other", b"one", &one)
        );
        // One part from each: neither message is signed.
        let mixed = [&one[..DSA_SIGNATURE], &two[DSA_SIGNATURE..]].concat();
        assert!(
            !verify(&public, b"test", b"one", &mixed) && !verify(&public, b"test", b"two", &mixed)
        );
        // The key of someone else for one of the parts.
        let foreign = [&public[..DSA_PUBLIC], &other.public()[DSA_PUBLIC..]].concat();
        assert!(!verify(&foreign, b"test", b"one", &one));
        let theirs = other.sign(b"test", b"one");
        assert!(!verify(
            &public,
            b"test",
            b"one",
            &[&one[..DSA_SIGNATURE], &theirs[DSA_SIGNATURE..]].concat()
        ));
        assert!(!verify(
            &public,
            b"test",
            b"one",
            &[&theirs[..DSA_SIGNATURE], &one[DSA_SIGNATURE..]].concat()
        ));
        for at in [0, 100, DSA_SIGNATURE - 1, DSA_SIGNATURE, SIGNATURE - 1] {
            let mut changed = one.clone();
            changed[at] ^= 1;
            assert!(!verify(&public, b"test", b"one", &changed), "byte {at}");
        }
        for length in [0, 64, DSA_SIGNATURE, SIGNATURE - 1] {
            assert!(!verify(&public, b"test", b"one", &one[..length]));
        }
        // Without its label, a part of ours is no signature of anything.
        let ed = VerifyingKey::from_bytes(public[DSA_PUBLIC..].try_into().unwrap()).unwrap();
        let part = ed25519_dalek::Signature::from_bytes(one[DSA_SIGNATURE..].try_into().unwrap());
        assert!(ed.verify_strict(b"one", &part).is_err());
    }

    #[test]
    fn both_parts_of_a_recovery_signature_count() {
        let key = Recovery::new(&[1; 32]);
        let public = key.public();
        assert!(is_recovery_public(&public));
        let (one, two) = (key.sign(b"test", b"one"), key.sign(b"test", b"two"));
        assert_eq!(
            (public.len(), one.len()),
            (RECOVERY_PUBLIC, RECOVERY_SIGNATURE)
        );
        assert!(verify_recovery(&public, b"test", b"one", &one));
        assert!(!verify_recovery(&public, b"other", b"one", &one));
        let mixed = [&one[..SLH_SIGNATURE], &two[SLH_SIGNATURE..]].concat();
        assert!(
            !verify_recovery(&public, b"test", b"one", &mixed)
                && !verify_recovery(&public, b"test", b"two", &mixed)
        );
        for at in [
            0,
            5000,
            SLH_SIGNATURE - 1,
            SLH_SIGNATURE,
            RECOVERY_SIGNATURE - 1,
        ] {
            let mut changed = one.clone();
            changed[at] ^= 1;
            assert!(
                !verify_recovery(&public, b"test", b"one", &changed),
                "byte {at}"
            );
        }
        assert!(!verify(&public, b"test", b"one", &one));
    }

    #[test]
    fn both_parts_of_a_box_count() {
        let (key, other) = (Box::new(&[1; 32]), Box::new(&[2; 32]));
        assert!(is_box_public(key.public()));
        let (ciphertext, secret) = encapsulate(key.public()).unwrap();
        assert_eq!(
            (key.public().len(), ciphertext.len()),
            (BOX_PUBLIC, CIPHERTEXT)
        );
        assert_eq!(*key.decapsulate(&ciphertext).unwrap(), *secret);
        let differs = |key: &Box, ciphertext: &[u8]| {
            key.decapsulate(ciphertext)
                .is_none_or(|got| *got != *secret)
        };
        assert!(differs(&other, &ciphertext));
        for at in [0, KEM_CIPHERTEXT - 1, KEM_CIPHERTEXT, CIPHERTEXT - 1] {
            let mut changed = ciphertext.clone();
            changed[at] ^= 1;
            assert!(differs(&key, &changed), "byte {at}");
        }
        assert!(key.decapsulate(&ciphertext[1..]).is_none());
        // A key that would make the old half of the secret known to everyone.
        let mut weak = key.public().to_vec();
        weak[KEM_PUBLIC..].fill(0);
        assert!(encapsulate(&weak).is_none());
        let mut zero = ciphertext.clone();
        zero[KEM_CIPHERTEXT..].fill(0);
        assert!(key.decapsulate(&zero).is_none());
        // Numbers in the key that are too high.
        let mut wrong = key.public().to_vec();
        wrong[..3].fill(0xff);
        assert!(!is_box_public(&wrong));
    }

    /// The secret is a hash of all that went into it, in this order.
    #[test]
    fn what_the_secret_is_made_of() {
        let all = [
            &[1; 32][..],
            &[2; 32],
            &[3; CIPHERTEXT],
            &[4; BOX_PUBLIC],
            b"BYO-MLKEM1024-X25519-SHA3-256",
        ]
        .concat();
        let expected: [u8; 32] = Sha3_256::digest(&all).into();
        assert_eq!(
            *combine(&[1; 32], &[2; 32], &[3; CIPHERTEXT], &[4; BOX_PUBLIC]),
            expected
        );
    }
}
