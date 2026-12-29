//! AES-256-GCM, which browsers can do by themselves. A sealed part is 12 random bytes, the data, and 16 bytes that only fit
//! if nothing was changed. Which drop and which part it is counts, too, so parts can't be exchanged.

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use ring::aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};

/// How much longer a part is once it is sealed
pub const MORE: usize = NONCE_LEN + 16;

#[derive(Clone)]
pub struct Key([u8; 32]);

/// It belongs in no log.
impl std::fmt::Debug for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Key")
    }
}

pub fn random<const N: usize>() -> [u8; N] {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).expect("the system has random numbers");
    bytes
}

fn context(drop: &str, number: u32) -> Vec<u8> {
    let mut context = drop.as_bytes().to_vec();
    context.extend(number.to_be_bytes());
    context
}

impl Key {
    #[expect(clippy::new_without_default, reason = "each is another one")]
    pub fn new() -> Self {
        Self(random())
    }

    /// As it is in a link
    pub fn parse(text: &str) -> Option<Self> {
        let bytes = URL_SAFE_NO_PAD.decode(text).ok()?;
        Some(Self(bytes.try_into().ok()?))
    }

    pub fn text(&self) -> String {
        URL_SAFE_NO_PAD.encode(self.0)
    }

    fn cipher(&self) -> LessSafeKey {
        let key = UnboundKey::new(&AES_256_GCM, &self.0);
        LessSafeKey::new(key.expect("it has the right length"))
    }

    pub fn seal(&self, drop: &str, number: u32, data: &[u8]) -> Vec<u8> {
        let nonce: [u8; NONCE_LEN] = random();
        let mut inner = data.to_vec();
        let aad = Aad::from(context(drop, number));
        let nonce_ = Nonce::assume_unique_for_key(nonce);
        let sealed = self
            .cipher()
            .seal_in_place_append_tag(nonce_, aad, &mut inner);
        sealed.expect("parts aren't that long");
        let mut whole = nonce.to_vec();
        whole.append(&mut inner);
        whole
    }

    /// `None` if it isn't exactly what was sealed for this place
    pub fn open(&self, drop: &str, number: u32, sealed: &[u8]) -> Option<Vec<u8>> {
        let (nonce, rest) = sealed.split_first_chunk::<NONCE_LEN>()?;
        let mut data = rest.to_vec();
        let aad = Aad::from(context(drop, number));
        let nonce = Nonce::assume_unique_for_key(*nonce);
        let length = self
            .cipher()
            .open_in_place(nonce, aad, &mut data)
            .ok()?
            .len();
        data.truncate(length);
        Some(data)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_in_its_place() {
        let key = Key::parse(&Key::new().text()).unwrap();
        let sealed = key.seal("kab", 7, b"hello");
        assert_eq!(sealed.len(), 5 + MORE);
        assert_eq!(key.open("kab", 7, &sealed).unwrap(), b"hello");
        assert!(key.open("kab", 8, &sealed).is_none());
        assert!(key.open("kac", 7, &sealed).is_none());
        assert!(Key::new().open("kab", 7, &sealed).is_none());
        assert!(key.open("kab", 7, &sealed[..20]).is_none());
        let mut other = sealed.clone();
        other[14] ^= 1;
        assert!(key.open("kab", 7, &other).is_none());
        assert_ne!(sealed, key.seal("kab", 7, b"hello"));
        assert!(Key::parse("short").is_none());
    }

    /// Made by `page/check.js`, with the cipher of a browser and with our own
    #[test]
    fn what_the_page_seals() {
        let key = Key::parse("AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8").unwrap();
        let sealed = URL_SAFE_NO_PAD.decode(SEALED_THERE).unwrap();
        assert_eq!(
            key.open("kdrop", 3, &sealed).unwrap(),
            "Grüße aus dem Browser".as_bytes()
        );
    }

    const SEALED_THERE: &str =
        "HNngdFvZGgWGQ7kbGDeSVxkoQ71h7cR8vc4AFRq3a56ymIN054X_PLEj4CTWjcEH8_u-";
}
