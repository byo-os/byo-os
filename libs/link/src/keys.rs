//! Keys of devices and accounts, and what is signed and sealed with them. What the algorithms are is in `suite`.

use std::fmt;
use std::sync::{Arc, OnceLock};

use bip39::{Language, Mnemonic};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, XChaCha20Poly1305};
use ed25519_dalek::{Signer as _, SigningKey, VerifyingKey};
use hkdf::Hkdf;
use serde::{Deserialize, Serialize};
use sha2::Sha512;
use zeroize::{Zeroize, Zeroizing};

use crate::suite;
pub use crate::suite::SUITE;
use crate::wire::{Reader, Writer};
use crate::{
    AccountId, BoxId, DeviceId, Error, Result, TransportId, base32, base64ed, from_base32, random,
};

/// The most that can be sealed at once.
pub const SEALED_MESSAGE: usize = 4 << 20;

macro_rules! hidden {
    ($($name:ident)*) => {$(
        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(concat!(stringify!($name), "(…)"))
            }
        }
    )*};
}
hidden! { SignSecret TransportSecret BoxSecret RecoveryKey AccountKey Signature TransportProof Opened }

/// Without the number of the suite in front of it, which has to be ours.
fn of_suite<'a>(bytes: &'a [u8], what: &'static str) -> Result<&'a [u8]> {
    match bytes.split_first() {
        Some((&SUITE, rest)) => Ok(rest),
        Some((0, _)) | None => Err(Error::Malformed(what)),
        Some((other, _)) => Err(Error::Suite(*other)),
    }
}

fn with_suite(bytes: &[u8]) -> Vec<u8> {
    let mut all = Vec::with_capacity(1 + bytes.len());
    all.push(SUITE);
    all.extend_from_slice(bytes);
    all
}

macro_rules! publics {
    ($($(#[$doc:meta])* $name:ident, $what:literal, $fits:expr;)*) => {$(
        $(#[$doc])*
        #[derive(Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
        #[serde(try_from = "String", into = "String")]
        pub struct $name(Arc<[u8]>);

        impl $name {
            pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
                if $fits(of_suite(bytes, $what)?) { Ok(Self(bytes.into())) } else { Err(Error::Malformed($what)) }
            }

            pub fn as_bytes(&self) -> &[u8] {
                &self.0
            }

            pub fn suite(&self) -> u8 {
                self.0[0]
            }
        }

        impl From<$name> for String {
            fn from(key: $name) -> String {
                base64ed::text(&key.0)
            }
        }

        impl TryFrom<String> for $name {
            type Error = Error;

            fn try_from(text: String) -> Result<Self> {
                Self::from_bytes(&base64ed::bytes(&text).ok_or(Error::Malformed($what))?)
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, concat!(stringify!($name), "({})"), blake3::hash(&self.0).to_hex())
            }
        }
    )*};
}

publics! {
    /// What a device signs with.
    SignPublic, "a key", suite::is_sign_public;
    /// What others encrypt for.
    BoxPublic, "a key", suite::is_box_public;
    /// What the recovery key signs with.
    RecoverySign, "a recovery key", suite::is_recovery_public;
}

impl SignPublic {
    pub fn id(&self) -> DeviceId {
        DeviceId(blake3::derive_key("byo-link who a device is v1", &self.0))
    }

    pub fn verify(&self, purpose: &str, message: &[u8], signature: &Signature) -> bool {
        // The signature has a suite of its own, which can't be another one than that of the key.
        of_suite(&signature.0, "").is_ok_and(|signature| {
            suite::verify(&self.0[1..], purpose.as_bytes(), message, signature)
        })
    }
}

impl BoxPublic {
    pub fn id(&self) -> BoxId {
        BoxId(blake3::derive_key(
            "byo-link which key to seal for v1",
            &self.0,
        ))
    }
}

impl RecoverySign {
    /// In the log, it is the author of operations as if it were a device.
    pub(crate) fn id(&self) -> DeviceId {
        DeviceId(blake3::derive_key(
            "byo-link which recovery key v1",
            &self.0,
        ))
    }

    pub(crate) fn verify(&self, purpose: &str, message: &[u8], signature: &Signature) -> bool {
        of_suite(&signature.0, "").is_ok_and(|signature| {
            suite::verify_recovery(&self.0[1..], purpose.as_bytes(), message, signature)
        })
    }
}

/// Whether new keys may take the place of old ones. Nobody goes back to an older suite.
pub(crate) fn may_replace(old: u8, new: u8) -> bool {
    new >= old
}

/// Of a device, or a much longer one of the recovery key.
#[derive(Clone, PartialEq, Eq)]
pub struct Signature(Vec<u8>);

impl Signature {
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        let length = of_suite(bytes, "a signature")?.len();
        if length != suite::SIGNATURE && length != suite::RECOVERY_SIGNATURE {
            return Err(Error::Malformed("a signature"));
        }
        Ok(Self(bytes.to_vec()))
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    pub(crate) fn is_of_recovery(&self) -> bool {
        self.0.len() == 1 + suite::RECOVERY_SIGNATURE
    }
}

struct SignInside {
    seed: Zeroizing<[u8; 32]>,
    key: suite::Sign,
    public: SignPublic,
}

#[derive(Clone)]
pub struct SignSecret(Arc<SignInside>);

impl SignSecret {
    pub fn generate() -> Self {
        Self::from_seed(Zeroizing::new(random()))
    }

    fn from_seed(seed: Zeroizing<[u8; 32]>) -> Self {
        let key = suite::Sign::new(&seed);
        let public = SignPublic(with_suite(&key.public()).into());
        Self(Arc::new(SignInside { seed, key, public }))
    }

    pub fn public(&self) -> &SignPublic {
        &self.0.public
    }

    pub fn sign(&self, purpose: &str, message: &[u8]) -> Signature {
        Signature(with_suite(&self.0.key.sign(purpose.as_bytes(), message)))
    }
}

/// That someone has the key of a connection.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct TransportProof(pub [u8; 64]);

/// The key of connections. Others learn it with the account, and it can be exchanged.
#[derive(Clone)]
pub struct TransportSecret(SigningKey);

/// What a proof is for goes into it, so that it can't be used for something else.
fn with_purpose(purpose: &str, message: &[u8]) -> Vec<u8> {
    let mut all = Vec::with_capacity(purpose.len() + 1 + message.len());
    // No purpose has a zero in it, so there is only one way to read this.
    all.extend(purpose.bytes().filter(|byte| *byte != 0));
    all.push(0);
    all.extend_from_slice(message);
    all
}

impl TransportSecret {
    pub fn generate() -> Self {
        Self::from_bytes(&Zeroizing::new(random()))
    }

    pub fn from_bytes(bytes: &[u8; 32]) -> Self {
        Self(SigningKey::from_bytes(bytes))
    }

    pub fn to_bytes(&self) -> Zeroizing<[u8; 32]> {
        Zeroizing::new(self.0.to_bytes())
    }

    pub fn id(&self) -> TransportId {
        TransportId(self.0.verifying_key().to_bytes())
    }

    /// Only to show that this key is ours. TLS signs with it, too, but always with 64 spaces before it.
    pub(crate) fn prove(&self, purpose: &str, message: &[u8]) -> TransportProof {
        TransportProof(self.0.sign(&with_purpose(purpose, message)).to_bytes())
    }
}

pub(crate) fn is_proven(
    by: &TransportId,
    purpose: &str,
    message: &[u8],
    proof: &TransportProof,
) -> bool {
    VerifyingKey::from_bytes(&by.0).is_ok_and(|key| {
        key.verify_strict(
            &with_purpose(purpose, message),
            &ed25519_dalek::Signature::from_bytes(&proof.0),
        )
        .is_ok()
    })
}

struct BoxInside {
    seed: Zeroizing<[u8; 32]>,
    key: suite::Box,
    public: BoxPublic,
}

#[derive(Clone)]
pub struct BoxSecret(Arc<BoxInside>);

impl BoxSecret {
    pub fn generate() -> Self {
        Self::from_seed(Zeroizing::new(random()))
    }

    pub(crate) fn from_seed(seed: Zeroizing<[u8; 32]>) -> Self {
        let key = suite::Box::new(&seed);
        let public = BoxPublic(with_suite(key.public()).into());
        Self(Arc::new(BoxInside { seed, key, public }))
    }

    pub(crate) fn seed(&self) -> &[u8; 32] {
        &self.0.seed
    }

    pub fn public(&self) -> &BoxPublic {
        &self.0.public
    }
}

#[derive(Clone, Debug)]
pub struct DeviceKeys {
    pub sign: SignSecret,
    pub transport: TransportSecret,
    pub box_key: BoxSecret,
    /// That of the first key for signing.
    id: DeviceId,
}

const KEYS_FILE: &[u8] = b"byo-keys-v1\0";

impl DeviceKeys {
    pub fn generate() -> Self {
        let sign = SignSecret::generate();
        let id = sign.public().id();
        Self {
            sign,
            transport: TransportSecret::generate(),
            box_key: BoxSecret::generate(),
            id,
        }
    }

    pub fn id(&self) -> DeviceId {
        self.id
    }

    /// New keys for the same device, which only count once they are in the log.
    pub fn renewed(&self) -> Self {
        Self {
            sign: SignSecret::generate(),
            transport: self.transport.clone(),
            box_key: BoxSecret::generate(),
            id: self.id,
        }
    }

    pub fn to_bytes(&self) -> Zeroizing<Vec<u8>> {
        // With its size from the start, so that no copy is left behind when it grows.
        let mut bytes = Zeroizing::new(Vec::with_capacity(KEYS_FILE.len() + 1 + 32 * 4));
        bytes.extend_from_slice(KEYS_FILE);
        bytes.push(SUITE);
        bytes.extend_from_slice(&self.id.0);
        bytes.extend_from_slice(&self.sign.0.seed[..]);
        bytes.extend_from_slice(&self.transport.to_bytes()[..]);
        bytes.extend_from_slice(self.box_key.seed());
        bytes
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        let mut from = Reader::new(bytes, "the keys of this device");
        if from.raw(KEYS_FILE.len())? != KEYS_FILE {
            return Err(from.wrong());
        }
        let suite = from.u8()?;
        if suite != SUITE {
            return Err(Error::Suite(suite));
        }
        let id = DeviceId(from.array()?);
        let mut next = || Ok::<_, Error>(Zeroizing::new(from.array::<32>()?));
        let (sign, transport, box_key) = (next()?, next()?, next()?);
        from.end()?;
        Ok(Self {
            sign: SignSecret::from_seed(sign),
            transport: TransportSecret::from_bytes(&transport),
            box_key: BoxSecret::from_seed(box_key),
            id,
        })
    }
}

/// The key and nonce for one message. Each has a secret of its own, so no nonce is used twice with a key.
fn seal_key(secret: &[u8; 32], purpose: &str) -> Zeroizing<[u8; 44]> {
    let mut made = Zeroizing::new([0; 44]);
    Hkdf::<Sha512>::new(Some(b"byo-link seal v1"), secret)
        .expand(purpose.as_bytes(), &mut made[..])
        .expect("44 bytes are not too many");
    made
}

fn split(made: &[u8; 44]) -> (&[u8; 32], &[u8; 12]) {
    let (key, nonce) = made.split_first_chunk::<32>().expect("44 are more than 32");
    (key, nonce.first_chunk().expect("12 are left"))
}

/// Encrypts something for the owner of a key, without saying who it is from. Only for what is signed in another way.
/// `suite · ciphertext of the secret · encrypted message`
pub(crate) fn wrap(to: &BoxPublic, purpose: &str, message: &[u8]) -> Result<Vec<u8>> {
    let (ciphertext, secret) = suite::encapsulate(&to.0[1..]).ok_or(Error::Malformed("a key"))?;
    encrypt(&ciphertext, &secret, purpose, message)
}

fn encrypt(ciphertext: &[u8], secret: &[u8; 32], purpose: &str, message: &[u8]) -> Result<Vec<u8>> {
    let made = seal_key(secret, purpose);
    let (key, nonce) = split(&made);
    let hidden = ChaCha20Poly1305::new(key.into())
        .encrypt(
            nonce.into(),
            Payload {
                msg: message,
                aad: &[SUITE],
            },
        )
        .map_err(|_| Error::TooLarge)?;
    let mut sealed = Vec::with_capacity(1 + ciphertext.len() + hidden.len());
    sealed.push(SUITE);
    sealed.extend_from_slice(ciphertext);
    sealed.extend_from_slice(&hidden);
    Ok(sealed)
}

pub(crate) fn unwrap(with: &BoxSecret, purpose: &str, sealed: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
    let rest = of_suite(sealed, "a sealed message")?;
    let (ciphertext, hidden) = rest
        .split_at_checked(suite::CIPHERTEXT)
        .ok_or(Error::Malformed("a sealed message"))?;
    let secret = with.0.key.decapsulate(ciphertext).ok_or(Error::Signature)?;
    let made = seal_key(&secret, purpose);
    let (key, nonce) = split(&made);
    ChaCha20Poly1305::new(key.into())
        .decrypt(
            nonce.into(),
            Payload {
                msg: hidden,
                aad: &[SUITE],
            },
        )
        .map(Zeroizing::new)
        .map_err(|_| Error::Signature)
}

const SEAL: &str = "byo-seal-v1";

/// What the sender signs: also for whom and with which key, so nobody can send it on to someone else as if it were for them. `for_whom` is
/// more about the recipient, if there is any.
fn seal_signed(
    purpose: &str,
    ciphertext: &[u8],
    to: &BoxId,
    for_whom: &[u8],
    from: &DeviceId,
    message: &[u8],
) -> Vec<u8> {
    let mut signed = Writer(Vec::with_capacity(ciphertext.len() + message.len() + 256));
    signed.bytes(purpose.as_bytes());
    signed.raw(ciphertext);
    signed.raw(&to.0);
    signed.bytes(for_whom);
    signed.raw(&from.0);
    signed.raw(message);
    signed.0
}

/// Encrypts something for one device, which can check who has sent it. Nobody else sees that.
pub fn seal(from: &DeviceKeys, to: &BoxPublic, purpose: &str, message: &[u8]) -> Result<Vec<u8>> {
    seal_for(from, to, &[], purpose, message)
}

pub(crate) fn seal_for(
    from: &DeviceKeys,
    to: &BoxPublic,
    for_whom: &[u8],
    purpose: &str,
    message: &[u8],
) -> Result<Vec<u8>> {
    if message.len() > SEALED_MESSAGE {
        return Err(Error::TooLarge);
    }
    let (ciphertext, secret) = suite::encapsulate(&to.0[1..]).ok_or(Error::Malformed("a key"))?;
    let signed = Zeroizing::new(seal_signed(
        purpose,
        &ciphertext,
        &to.id(),
        for_whom,
        &from.id,
        message,
    ));
    let signature = from.sign.sign(SEAL, &signed);
    let mut inside = Writer(Vec::with_capacity(34 + signature.0.len() + message.len()));
    inside.raw(&from.id.0);
    inside.bytes(&signature.0);
    inside.raw(message);
    encrypt(&ciphertext, &secret, purpose, &Zeroizing::new(inside.0))
}

/// Something that was encrypted for us. Whom it is from is only what it says, until that was checked.
pub struct Opened {
    from: DeviceId,
    signature: Signature,
    signed: Zeroizing<Vec<u8>>,
    /// Where the message begins in what was signed.
    begin: usize,
}

impl Opened {
    pub fn claims(&self) -> DeviceId {
        self.from
    }

    /// The message, if this is the key of who sent it. The key has to be from the log of whoever it claims to be from.
    pub fn verify(self, key: &SignPublic) -> Result<Vec<u8>> {
        if key.verify(SEAL, &self.signed, &self.signature) {
            Ok(self.signed[self.begin..].to_vec())
        } else {
            Err(Error::Signature)
        }
    }

    /// The message before anything is checked. Only for those that say themselves how they can be.
    pub(crate) fn unchecked(&self) -> &[u8] {
        &self.signed[self.begin..]
    }
}

pub fn open(with: &BoxSecret, purpose: &str, sealed: &[u8]) -> Result<Opened> {
    open_for(with, &[], purpose, sealed)
}

pub(crate) fn open_for(
    with: &BoxSecret,
    for_whom: &[u8],
    purpose: &str,
    sealed: &[u8],
) -> Result<Opened> {
    if sealed.len() > SEALED_MESSAGE + (8 << 10) {
        return Err(Error::TooLarge);
    }
    let inside = unwrap(with, purpose, sealed)?;
    let ciphertext = sealed
        .get(1..1 + suite::CIPHERTEXT)
        .ok_or(Error::Malformed("a sealed message"))?;
    let mut read = Reader::new(&inside, "a sealed message");
    let from = DeviceId(read.array()?);
    let signature = Signature::from_bytes(read.bytes(1 + suite::SIGNATURE)?)?;
    let message = read.rest();
    let signed = Zeroizing::new(seal_signed(
        purpose,
        ciphertext,
        &with.public().id(),
        for_whom,
        &from,
        message,
    ));
    Ok(Opened {
        from,
        signature,
        begin: signed.len() - message.len(),
        signed,
    })
}

struct RecoveryInside {
    seed: Zeroizing<[u8; 32]>,
    /// Made when they are needed, as that takes a while.
    sign: OnceLock<(suite::Recovery, RecoverySign)>,
    box_key: OnceLock<BoxSecret>,
}

/// 256 random bits from which the keys are made that can bring an account back. The 24 words and the QR code are two ways to write them.
#[derive(Clone)]
pub struct RecoveryKey(Arc<RecoveryInside>);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecoveryPublic {
    pub sign: RecoverySign,
    pub box_key: BoxPublic,
}

const RECOVERY_TEXT: &str = "BYO-RECOVERY1:";

fn recovery_check(seed: &[u8; 32]) -> [u8; 4] {
    let hash = blake3::Hasher::new_derive_key("byo-link checksum of a recovery key v1")
        .update(seed)
        .finalize();
    *hash.as_bytes().first_chunk().expect("32 are more than 4")
}

impl RecoveryKey {
    pub fn generate() -> Self {
        Self::from_bytes(&Zeroizing::new(random()))
    }

    pub fn from_bytes(bytes: &[u8; 32]) -> Self {
        Self(Arc::new(RecoveryInside {
            seed: Zeroizing::new(*bytes),
            sign: OnceLock::new(),
            box_key: OnceLock::new(),
        }))
    }

    pub fn to_bytes(&self) -> Zeroizing<[u8; 32]> {
        self.0.seed.clone()
    }

    /// For a QR code, which is smaller with capitals.
    pub fn text(&self) -> Zeroizing<String> {
        let mut bytes = Zeroizing::new(Vec::with_capacity(36));
        bytes.extend_from_slice(&self.0.seed[..]);
        bytes.extend_from_slice(&recovery_check(&self.0.seed));
        let mut text = Zeroizing::new(String::with_capacity(RECOVERY_TEXT.len() + 58));
        text.push_str(RECOVERY_TEXT);
        text.push_str(&Zeroizing::new(base32(&bytes)));
        text.make_ascii_uppercase();
        text
    }

    pub fn words(&self) -> Zeroizing<String> {
        let words = Mnemonic::from_entropy(&self.0.seed[..]).expect("32 bytes are 24 words");
        let mut text = Zeroizing::new(String::with_capacity(24 * 9));
        for word in words.words() {
            if !text.is_empty() {
                text.push(' ');
            }
            text.push_str(word);
        }
        text
    }

    /// Takes the text of the QR code and the words, also with capitals, any spaces, numbers in front of the words, and only the first four
    /// letters of a word, which are enough.
    pub fn parse(text: &str) -> Result<Self> {
        let text = text.trim();
        if let Some(front) = text.get(..RECOVERY_TEXT.len())
            && front.eq_ignore_ascii_case(RECOVERY_TEXT)
        {
            return Self::parse_text(&text[RECOVERY_TEXT.len()..]);
        }
        let mut whole = Zeroizing::new(String::with_capacity(24 * 9));
        let mut count = 0;
        for word in text
            .split(|one: char| !one.is_alphabetic())
            .filter(|word| !word.is_empty())
        {
            count += 1;
            if count > 24 {
                return Err(Error::Words);
            }
            let word = whole_word(word).ok_or(Error::UnknownWord(count))?;
            if count > 1 {
                whole.push(' ');
            }
            whole.push_str(word);
        }
        if count != 24 {
            return Err(Error::Words);
        }
        let words =
            Mnemonic::parse_in_normalized(Language::English, &whole).map_err(|_| Error::Words)?;
        let (mut bytes, length) = words.to_entropy_array();
        let taken = bytes
            .first_chunk::<32>()
            .filter(|_| length == 32)
            .map(Self::from_bytes);
        bytes.zeroize();
        taken.ok_or(Error::Words)
    }

    fn parse_text(text: &str) -> Result<Self> {
        let wrong = Error::Malformed("a recovery key");
        if text.len() != 58 {
            return Err(wrong);
        }
        let bytes = Zeroizing::new(from_base32(text).ok_or(wrong.clone())?);
        let (seed, check) = bytes.split_first_chunk::<32>().ok_or(wrong.clone())?;
        if *check != recovery_check(seed) {
            return Err(wrong);
        }
        Ok(Self::from_bytes(seed))
    }

    fn signing(&self) -> &(suite::Recovery, RecoverySign) {
        self.0.sign.get_or_init(|| {
            let key = suite::Recovery::new(&self.0.seed);
            let public = RecoverySign(with_suite(&key.public()).into());
            (key, public)
        })
    }

    pub(crate) fn sign(&self, purpose: &str, message: &[u8]) -> Signature {
        Signature(with_suite(
            &self.signing().0.sign(purpose.as_bytes(), message),
        ))
    }

    pub(crate) fn box_secret(&self) -> &BoxSecret {
        self.0
            .box_key
            .get_or_init(|| BoxSecret::from_seed(suite::derive(&self.0.seed, "recovery box")))
    }

    pub fn public(&self) -> RecoveryPublic {
        RecoveryPublic {
            sign: self.signing().1.clone(),
            box_key: self.box_secret().public().clone(),
        }
    }
}

/// The word of the list that someone has typed, or begun with at least four letters.
pub(crate) fn whole_word(typed: &str) -> Option<&'static str> {
    // None is longer than 8 letters.
    if typed.len() > 16 {
        return None;
    }
    let typed = typed.to_lowercase();
    let list = Language::English.word_list();
    if let Some(word) = list.iter().find(|word| **word == typed) {
        return Some(word);
    }
    // In this list, no two words begin with the same four letters.
    (typed.len() >= 4).then(|| list.iter().find(|word| word.starts_with(&typed)).copied())?
}

/// The word with a number below 2048.
pub(crate) fn word(number: u16) -> &'static str {
    Language::English.word_list()[usize::from(number % 2048)]
}

/// A key that all devices of an account have, for what is synchronized or stored somewhere else. There is a new one whenever a device goes.
#[derive(Clone)]
pub struct AccountKey {
    pub generation: u32,
    /// Says which key it is, without giving it away.
    pub check: [u8; 32],
    secret: Zeroizing<[u8; 32]>,
}

impl PartialEq for AccountKey {
    fn eq(&self, other: &Self) -> bool {
        self.generation == other.generation && self.check == other.check
    }
}

const ACCOUNT_SEAL_VERSION: u8 = 1;

impl AccountKey {
    pub(crate) fn generate(account: &AccountId, generation: u32) -> Self {
        Self::from_secret(account, generation, Zeroizing::new(random()))
    }

    fn from_secret(account: &AccountId, generation: u32, secret: Zeroizing<[u8; 32]>) -> Self {
        let check = blake3::Hasher::new_derive_key("byo-link which account key v1")
            .update(&account.0)
            .update(&generation.to_be_bytes())
            .update(&secret[..])
            .finalize();
        Self {
            generation,
            check: *check.as_bytes(),
            secret,
        }
    }

    /// For one device, or the next key.
    pub(crate) fn to_bytes(&self) -> Zeroizing<Vec<u8>> {
        let mut bytes = Zeroizing::new(Vec::with_capacity(36));
        bytes.extend_from_slice(&self.generation.to_be_bytes());
        bytes.extend_from_slice(&self.secret[..]);
        bytes
    }

    pub(crate) fn from_bytes(account: &AccountId, bytes: &[u8]) -> Result<Self> {
        let mut from = Reader::new(bytes, "the key of the account");
        let generation = from.u32()?;
        let secret = Zeroizing::new(from.array()?);
        from.end()?;
        Ok(Self::from_secret(account, generation, secret))
    }

    fn cipher(&self, purpose: &str) -> XChaCha20Poly1305 {
        let mut hasher = blake3::Hasher::new_derive_key("byo-link sealing with an account key v1");
        hasher.update(&self.secret[..]).update(purpose.as_bytes());
        let key = Zeroizing::new(*hasher.finalize().as_bytes());
        XChaCha20Poly1305::new((&*key).into())
    }

    pub fn seal(&self, purpose: &str, message: &[u8]) -> Result<Vec<u8>> {
        if message.len() > SEALED_MESSAGE {
            return Err(Error::TooLarge);
        }
        let mut sealed = Vec::with_capacity(49 + message.len());
        sealed.push(ACCOUNT_SEAL_VERSION);
        sealed.extend_from_slice(&self.check[..8]);
        let nonce = random::<24>();
        let hidden = self
            .cipher(purpose)
            .encrypt(
                (&nonce).into(),
                Payload {
                    msg: message,
                    aad: &sealed,
                },
            )
            .map_err(|_| Error::TooLarge)?;
        sealed.extend_from_slice(&nonce);
        sealed.extend_from_slice(&hidden);
        Ok(sealed)
    }

    pub fn fits(&self, sealed: &[u8]) -> bool {
        sealed.get(1..9) == Some(&self.check[..8])
    }

    pub fn open(&self, purpose: &str, sealed: &[u8]) -> Result<Vec<u8>> {
        if sealed.len() > SEALED_MESSAGE + 256 {
            return Err(Error::TooLarge);
        }
        let mut from = Reader::new(sealed, "a sealed message");
        let front = from.raw(9)?;
        if front.first() != Some(&ACCOUNT_SEAL_VERSION) {
            return Err(Error::Newer);
        }
        if !self.fits(sealed) {
            return Err(Error::NoKey);
        }
        let nonce = from.array::<24>()?;
        self.cipher(purpose)
            .decrypt(
                (&nonce).into(),
                Payload {
                    msg: from.rest(),
                    aad: front,
                },
            )
            .map_err(|_| Error::Signature)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_can_be_stored() {
        let keys = DeviceKeys::generate().renewed();
        let bytes = keys.to_bytes();
        let again = DeviceKeys::from_bytes(&bytes).unwrap();
        let all = |keys: &DeviceKeys| {
            (
                keys.id(),
                keys.sign.public().clone(),
                keys.transport.id(),
                keys.box_key.public().clone(),
            )
        };
        assert_eq!(all(&keys), all(&again));
        assert_ne!(
            keys.id(),
            keys.sign.public().id(),
            "the ID is that of the first key"
        );
        for length in 0..bytes.len() {
            assert!(DeviceKeys::from_bytes(&bytes[..length]).is_err());
        }
        assert!(DeviceKeys::from_bytes(&[&bytes[..], &[0]].concat()).is_err());
        assert_eq!(format!("{:?}", keys.sign), "SignSecret(…)");
    }

    #[test]
    fn signatures_have_a_purpose() {
        let secret = SignSecret::generate();
        let signature = secret.sign("one", b"text");
        assert!(secret.public().verify("one", b"text", &signature));
        assert!(!secret.public().verify("two", b"text", &signature));
        assert!(!secret.public().verify("one", b"Text", &signature));
        assert!(
            !SignSecret::generate()
                .public()
                .verify("one", b"text", &signature)
        );
        assert_eq!(
            Signature::from_bytes(signature.as_bytes()).unwrap(),
            signature
        );

        let transport = TransportSecret::generate();
        let proof = transport.prove("one", b"text");
        assert!(is_proven(&transport.id(), "one", b"text", &proof));
        assert!(!is_proven(&transport.id(), "two", b"text", &proof));
        // With this key, a signature of zeros would fit some messages.
        let mut weak = [0; 32];
        weak[0] = 1;
        let mut one = [0; 64];
        one[0] = 1;
        assert!(!is_proven(
            &TransportId(weak),
            "one",
            b"text",
            &TransportProof([0; 64])
        ));
        assert!(!is_proven(
            &TransportId(weak),
            "one",
            b"text",
            &TransportProof(one)
        ));
    }

    /// Whoever names a suite that we don't know gets nowhere, in none of the things that have one.
    #[test]
    fn unknown_suites_are_an_error() {
        let keys = DeviceKeys::generate();
        let changed = |bytes: &[u8], suite: u8| [&[suite], &bytes[1..]].concat();
        let sealed = seal(&keys, keys.box_key.public(), "test", b"hello").unwrap();
        for suite in [2, 9, 255] {
            let error = Some(Error::Suite(suite));
            assert_eq!(
                SignPublic::from_bytes(&changed(keys.sign.public().as_bytes(), suite)).err(),
                error
            );
            assert_eq!(
                BoxPublic::from_bytes(&changed(keys.box_key.public().as_bytes(), suite)).err(),
                error
            );
            assert_eq!(
                Signature::from_bytes(&changed(keys.sign.sign("a", b"b").as_bytes(), suite)).err(),
                error
            );
            assert_eq!(
                open(&keys.box_key, "test", &changed(&sealed, suite)).err(),
                error
            );
            let mut file = keys.to_bytes();
            file[KEYS_FILE.len()] = suite;
            assert_eq!(DeviceKeys::from_bytes(&file).err(), error);
        }
        assert!(matches!(
            SignPublic::from_bytes(&changed(keys.sign.public().as_bytes(), 0)),
            Err(Error::Malformed(_))
        ));
        assert!(may_replace(1, 1) && may_replace(1, 2) && !may_replace(2, 1));
    }

    #[test]
    fn publics_in_json() {
        let keys = DeviceKeys::generate();
        let text = serde_json::to_string(keys.sign.public()).unwrap();
        assert_eq!(
            &serde_json::from_str::<SignPublic>(&text).unwrap(),
            keys.sign.public()
        );
        assert!(serde_json::from_str::<BoxPublic>(&text).is_err());
        assert!(
            serde_json::from_str::<SignPublic>("\"\"").is_err()
                && serde_json::from_str::<SignPublic>("\"AQ\"").is_err()
        );
    }

    #[test]
    fn sealed_for_one_device() {
        let (from, to, other) = (
            DeviceKeys::generate(),
            BoxSecret::generate(),
            DeviceKeys::generate(),
        );
        for message in [&b""[..], b"hello", &[7; 10_000]] {
            let sealed = seal(&from, to.public(), "test", message).unwrap();
            let opened = open(&to, "test", &sealed).unwrap();
            assert_eq!(opened.claims(), from.id());
            assert_eq!(opened.verify(from.sign.public()).unwrap(), message);
            assert_eq!(
                open(&to, "test", &sealed)
                    .unwrap()
                    .verify(other.sign.public()),
                Err(Error::Signature)
            );
            assert_ne!(seal(&from, to.public(), "test", message).unwrap(), sealed);
            assert!(open(&to, "other", &sealed).is_err());
            assert!(open(&other.box_key, "test", &sealed).is_err());
        }
        let sealed = seal(&from, to.public(), "test", b"hello").unwrap();
        assert!(
            !sealed.windows(32).any(|part| part == from.id().0),
            "nobody else sees who has sent it"
        );
        for at in (0..sealed.len()).step_by(97).chain([sealed.len() - 1]) {
            let mut changed = sealed.clone();
            changed[at] ^= 1;
            assert!(open(&to, "test", &changed).is_err(), "byte {at}");
            assert!(open(&to, "test", &sealed[..at]).is_err());
        }
        assert_eq!(
            seal(&from, to.public(), "test", &vec![0; SEALED_MESSAGE + 1]),
            Err(Error::TooLarge)
        );
        assert!(
            seal(&from, to.public(), "test", &vec![0; SEALED_MESSAGE])
                .is_ok_and(|sealed| open(&to, "test", &sealed).is_ok())
        );
    }

    /// Whoever gets a message can't give it to someone else as if it had been for them.
    #[test]
    fn sealed_messages_cannot_be_passed_on() {
        let (from, eve, ben) = (
            DeviceKeys::generate(),
            DeviceKeys::generate(),
            DeviceKeys::generate(),
        );
        let sealed = seal(&from, eve.box_key.public(), "test", b"hello").unwrap();
        let inside = unwrap(&eve.box_key, "test", &sealed).unwrap();
        let forged = wrap(ben.box_key.public(), "test", &inside).unwrap();
        let opened = open(&ben.box_key, "test", &forged).unwrap();
        assert_eq!(opened.claims(), from.id());
        assert_eq!(opened.verify(from.sign.public()), Err(Error::Signature));

        // More about the recipient counts as well.
        let sealed = seal_for(&from, ben.box_key.public(), b"one", "test", b"hello").unwrap();
        assert!(
            open_for(&ben.box_key, b"one", "test", &sealed)
                .unwrap()
                .verify(from.sign.public())
                .is_ok()
        );
        assert!(
            open_for(&ben.box_key, b"two", "test", &sealed)
                .unwrap()
                .verify(from.sign.public())
                .is_err()
        );
    }

    #[test]
    fn recovery_keys() {
        let key = RecoveryKey::generate();
        let words = key.words();
        let same = |text: &str| RecoveryKey::parse(text).unwrap().to_bytes() == key.to_bytes();
        assert_eq!(words.split(' ').count(), 24);
        assert!(
            same(&words) && same(&key.text()) && same(&format!(" {}\n", key.text().to_lowercase()))
        );

        let mut sloppy = String::new();
        for (at, word) in words.split(' ').enumerate() {
            sloppy += &format!(
                "{}. {}\n",
                at + 1,
                word.chars().take(4).collect::<String>().to_uppercase()
            );
        }
        assert!(same(&sloppy));

        let few = words.rsplit_once(' ').unwrap().0;
        assert_eq!(RecoveryKey::parse(few).err(), Some(Error::Words));
        assert_eq!(
            RecoveryKey::parse(&format!("{few} notaword")).err(),
            Some(Error::UnknownWord(24))
        );
        assert_eq!(
            RecoveryKey::parse(&format!("{} zoo", &**words)).err(),
            Some(Error::Words)
        );
        // The checksum has 8 bits, so most other words don't fit.
        let wrong = (0..100)
            .filter(|at| RecoveryKey::parse(&format!("{few} {}", word(*at))).is_ok())
            .count();
        assert!(wrong < 10);
        let text = key.text().to_string();
        for at in RECOVERY_TEXT.len()..text.len() {
            let mut changed = text.clone().into_bytes();
            changed[at] = if changed[at] == b'A' { b'B' } else { b'A' };
            assert!(RecoveryKey::parse(std::str::from_utf8(&changed).unwrap()).is_err());
        }
        for text in ["BYO-RECOVERY1:", "", "ééééééééééééééé", "byo-recovery1:é"] {
            assert!(RecoveryKey::parse(text).is_err());
        }

        let public = key.public();
        assert_eq!(RecoveryKey::parse(&words).unwrap().public(), public);
        let signature = key.sign("test", b"hello");
        assert!(signature.is_of_recovery() && public.sign.verify("test", b"hello", &signature));
        assert!(!public.sign.verify("test", b"hallo", &signature));
    }

    #[test]
    fn four_letters_are_enough() {
        let list = Language::English.word_list();
        for one in list {
            assert_eq!(whole_word(one), Some(*one));
            if one.len() >= 4 {
                assert_eq!(whole_word(&one[..4]), Some(*one));
            }
        }
        assert_eq!(whole_word("gui"), None);
        assert_eq!(whole_word(""), None);
    }

    #[test]
    fn account_keys() {
        let account = AccountId([3; 32]);
        let key = AccountKey::generate(&account, 4);
        let again = AccountKey::from_bytes(&account, &key.to_bytes()).unwrap();
        assert_eq!(again, key);
        let sealed = key.seal("notes", b"hello").unwrap();
        assert!(again.fits(&sealed));
        assert_eq!(again.open("notes", &sealed).unwrap(), b"hello");
        assert_eq!(again.open("other", &sealed), Err(Error::Signature));
        assert_eq!(
            AccountKey::generate(&account, 4).open("notes", &sealed),
            Err(Error::NoKey)
        );
        for at in 0..sealed.len() {
            let mut changed = sealed.clone();
            changed[at] ^= 1;
            assert!(key.open("notes", &changed).is_err());
            assert!(key.open("notes", &sealed[..at]).is_err());
        }
    }
}
