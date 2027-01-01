//! The files of KeePass, KDBX 4 (and KDBX 3, which are KDBX 4 once they are changed): everything is encrypted, and signed with a key that comes from the
//! password. What is inside is XML (`xml.rs`).
//!
//! See <https://keepass.info/help/kb/kdbx.html>.

use byo_kit::tr;
use std::io::{Read, Write};

use aes::cipher::block_padding::Pkcs7;
use aes::cipher::{
    BlockDecryptMut, BlockEncrypt, BlockEncryptMut, KeyInit, KeyIvInit, StreamCipher,
};
use base64::Engine;
use byo_kit::random;
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256, Sha512};
use zeroize::{Zeroize, Zeroizing};

const SIGNATURE: [u8; 8] = [0x03, 0xd9, 0xa2, 0x9a, 0x67, 0xfb, 0x4b, 0xb5];

const AES: [u8; 16] = uuid(0x31c1f2e6_bf71_4350_be58_05216afc5aff);
const TWOFISH: [u8; 16] = uuid(0xad68f29f_576f_4bb9_a36a_d47af965346c);
const CHACHA: [u8; 16] = uuid(0xd6038a2b_8b6f_4cb5_a524_339a31dbb59a);
const ARGON2D: [u8; 16] = uuid(0xef636ddf_8c29_444b_91f7_a9a403e30a0c);
const ARGON2ID: [u8; 16] = uuid(0x9e298b19_56db_4773_b23d_fc3ec6f0a1e6);
const AES_KDF: [u8; 16] = uuid(0xc9d9f39a_628a_4460_bf74_0d08c18a4fea);

/// Blocks that others write are this large, too.
const BLOCK: usize = 1 << 20;

/// Nobody should be able to have us use all memory, or wait forever.
const MOST_MEMORY: u64 = 2 << 30;
const MOST_WORK: u64 = 64 << 30;
const MOST_CONTENT: u64 = 512 << 20;

const fn uuid(id: u128) -> [u8; 16] {
    id.to_be_bytes()
}

#[derive(Debug, PartialEq)]
pub enum Error {
    /// It isn't one of these files, or a part of it is missing.
    Broken(&'static str),
    /// The password is wrong, or the start of the file was changed.
    WrongKey,
    /// Something that we don't know
    Unknown(&'static str),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Broken(what) => {
                f.write_str(&tr!("The file is damaged ({reason}).", reason = what))
            }
            Self::WrongKey => f.write_str(tr!("Incorrect password")),
            Self::Unknown(what) => f.write_str(what),
        }
    }
}

type Result<T> = std::result::Result<T, Error>;
pub type Secret = Zeroizing<Vec<u8>>;

fn sha256(parts: &[&[u8]]) -> Zeroizing<[u8; 32]> {
    let mut hash = Sha256::new();
    parts.iter().for_each(|p| hash.update(p));
    Zeroizing::new(hash.finalize().into())
}

fn sha512(parts: &[&[u8]]) -> Zeroizing<[u8; 64]> {
    let mut hash = Sha512::new();
    parts.iter().for_each(|p| hash.update(p));
    Zeroizing::new(hash.finalize().into())
}

/// Reads one thing after the other.
struct Input<'a>(&'a [u8]);

impl<'a> Input<'a> {
    fn take(&mut self, count: usize) -> Result<&'a [u8]> {
        let (taken, rest) =
            (self.0.split_at_checked(count)).ok_or(Error::Broken(tr!("it’s incomplete")))?;
        self.0 = rest;
        Ok(taken)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N]> {
        Ok(self.take(N)?.try_into().expect("it has this length"))
    }

    fn length(&mut self) -> Result<usize> {
        Ok(u32::from_le_bytes(self.array()?) as usize)
    }
}

/// How the password becomes a key, which takes a while on purpose
#[derive(Debug, Clone, PartialEq)]
pub enum Kdf {
    Argon2 {
        is_id: bool,
        salt: Vec<u8>,
        lanes: u32,
        /// In bytes
        memory: u64,
        rounds: u64,
        version: u32,
        /// Something that nobody uses
        key: Vec<u8>,
        data: Vec<u8>,
    },
    Aes {
        seed: [u8; 32],
        rounds: u64,
    },
}

impl Kdf {
    /// What KeePassXC uses now: 64 MB, and about half a second
    pub fn new() -> Self {
        Self::Argon2 {
            is_id: false,
            salt: random::bytes::<32>().to_vec(),
            lanes: 2,
            memory: 64 << 20,
            rounds: 10,
            version: 0x13,
            key: Vec::new(),
            data: Vec::new(),
        }
    }

    fn read(bytes: &[u8]) -> Result<Self> {
        let all = Dictionary::read(bytes)?;
        let id = all.bytes("$UUID")?;
        if id == AES_KDF {
            let seed = all.bytes("S")?;
            return Ok(Self::Aes {
                seed: seed
                    .try_into()
                    .map_err(|_| Error::Broken(tr!("invalid seed")))?,
                rounds: all.number("R")?,
            });
        }
        if id != ARGON2D && id != ARGON2ID {
            return Err(Error::Unknown(tr!(
                "This file uses an unsupported key derivation function."
            )));
        }
        let small = |name| u32::try_from(all.number(name)?).map_err(|_| Error::Broken("Argon2"));
        Ok(Self::Argon2 {
            is_id: id == ARGON2ID,
            salt: all.bytes("S")?.to_vec(),
            lanes: small("P")?,
            memory: all.number("M")?,
            rounds: all.number("I")?,
            version: small("V")?,
            key: all.bytes("K").unwrap_or_default().to_vec(),
            data: all.bytes("A").unwrap_or_default().to_vec(),
        })
    }

    fn write(&self) -> Vec<u8> {
        let mut all = Dictionary::default();
        match self {
            Self::Aes { seed, rounds } => {
                all.put(0x42, "$UUID", &AES_KDF);
                all.put(0x05, "R", &rounds.to_le_bytes());
                all.put(0x42, "S", seed);
            }
            Self::Argon2 {
                is_id,
                salt,
                lanes,
                memory,
                rounds,
                version,
                key,
                data,
            } => {
                all.put(0x42, "$UUID", if *is_id { &ARGON2ID } else { &ARGON2D });
                all.put(0x42, "S", salt);
                all.put(0x04, "P", &lanes.to_le_bytes());
                all.put(0x05, "M", &memory.to_le_bytes());
                all.put(0x05, "I", &rounds.to_le_bytes());
                all.put(0x04, "V", &version.to_le_bytes());
                for (name, value) in [("K", key), ("A", data)] {
                    if !value.is_empty() {
                        all.put(0x42, name, value);
                    }
                }
            }
        }
        all.write()
    }

    fn key(&self, composite: &[u8; 32]) -> Result<Zeroizing<[u8; 32]>> {
        let mut out = Zeroizing::new([0; 32]);
        match self {
            Self::Argon2 {
                is_id,
                salt,
                lanes,
                memory,
                rounds,
                version,
                key,
                data,
            } => {
                if *memory > MOST_MEMORY || memory.saturating_mul(*rounds) > MOST_WORK {
                    return Err(Error::Unknown(tr!(
                        "Opening this file requires too much memory or time."
                    )));
                }
                let bad = |_| Error::Broken("Argon2");
                let algorithm = match is_id {
                    true => argon2::Algorithm::Argon2id,
                    false => argon2::Algorithm::Argon2d,
                };
                let mut params = argon2::ParamsBuilder::new();
                params
                    .m_cost((memory / 1024) as u32)
                    .t_cost(u32::try_from(*rounds).map_err(|_| Error::Broken("Argon2"))?)
                    .p_cost(*lanes)
                    .output_len(32);
                if !data.is_empty() {
                    params.data(argon2::AssociatedData::new(data).map_err(bad)?);
                }
                let params = params.build().map_err(bad)?;
                let version = argon2::Version::try_from(*version).map_err(bad)?;
                let argon = match key.is_empty() {
                    true => argon2::Argon2::new(algorithm, version, params),
                    false => argon2::Argon2::new_with_secret(key, algorithm, version, params)
                        .map_err(bad)?,
                };
                argon
                    .hash_password_into(composite, salt, &mut *out)
                    .map_err(bad)?;
            }
            Self::Aes { seed, rounds } => {
                if *rounds > MOST_WORK / 32 {
                    return Err(Error::Unknown(tr!(
                        "Opening this file requires too much time."
                    )));
                }
                let cipher = aes::Aes256::new(seed.into());
                let mut key = Zeroizing::new(*composite);
                for half in key.as_chunks_mut::<16>().0 {
                    let half = aes::Block::from_mut_slice(half);
                    (0..*rounds).for_each(|_| cipher.encrypt_block(half));
                }
                out = sha256(&[&*key]);
            }
        }
        Ok(out)
    }
}

/// Names with values of some types
#[derive(Default)]
struct Dictionary(Vec<(u8, String, Vec<u8>)>);

impl Dictionary {
    fn read(bytes: &[u8]) -> Result<Self> {
        let mut input = Input(bytes);
        if input.array::<2>()?[1] != 1 {
            return Err(Error::Unknown(tr!(
                "This file is from a newer version of KeePass, which isn’t supported."
            )));
        }
        let mut all = Vec::new();
        loop {
            let [kind] = input.array()?;
            if kind == 0 {
                return Ok(Self(all));
            }
            let length = input.length()?;
            let name = String::from_utf8_lossy(input.take(length)?).into_owned();
            let length = input.length()?;
            all.push((kind, name, input.take(length)?.to_vec()));
        }
    }

    fn put(&mut self, kind: u8, name: &str, value: &[u8]) {
        self.0.push((kind, name.to_owned(), value.to_vec()));
    }

    fn write(&self) -> Vec<u8> {
        let mut out = vec![0, 1];
        for (kind, name, value) in &self.0 {
            out.push(*kind);
            for part in [name.as_bytes(), value] {
                out.extend((part.len() as u32).to_le_bytes());
                out.extend(part);
            }
        }
        out.push(0);
        out
    }

    fn bytes(&self, name: &str) -> Result<&[u8]> {
        let found = self.0.iter().find(|(_, n, _)| n == name);
        found
            .map(|f| &*f.2)
            .ok_or(Error::Broken(tr!("invalid key")))
    }

    fn number(&self, name: &str) -> Result<u64> {
        let bytes = self.bytes(name)?;
        let mut all = [0; 8];
        let part = all
            .get_mut(..bytes.len())
            .ok_or(Error::Broken(tr!("invalid number")))?;
        part.copy_from_slice(bytes);
        Ok(u64::from_le_bytes(all))
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Cipher {
    Aes,
    Twofish,
    ChaCha,
}

impl Cipher {
    fn read(id: &[u8]) -> Result<Self> {
        match id {
            c if c == AES => Ok(Self::Aes),
            c if c == TWOFISH => Ok(Self::Twofish),
            c if c == CHACHA => Ok(Self::ChaCha),
            _ => Err(Error::Unknown(tr!(
                "This file uses unsupported encryption."
            ))),
        }
    }

    fn iv_size(self) -> usize {
        match self {
            Self::ChaCha => 12,
            _ => 16,
        }
    }

    fn decrypt(self, key: &[u8; 32], iv: &[u8], data: &[u8]) -> Result<Secret> {
        if iv.len() != self.iv_size() {
            return Err(Error::Broken(tr!("invalid header")));
        }
        let bad = |_| Error::Broken(tr!("invalid data"));
        let bad_iv = |_| Error::Broken(tr!("invalid header"));
        let data = match self {
            Self::Aes => cbc::Decryptor::<aes::Aes256>::new_from_slices(key, iv)
                .map_err(bad_iv)?
                .decrypt_padded_vec_mut::<Pkcs7>(data)
                .map_err(bad)?,
            Self::Twofish => cbc::Decryptor::<twofish::Twofish>::new_from_slices(key, iv)
                .map_err(bad_iv)?
                .decrypt_padded_vec_mut::<Pkcs7>(data)
                .map_err(bad)?,
            Self::ChaCha => {
                let mut data = data.to_vec();
                chacha(key, iv).apply_keystream(&mut data);
                data
            }
        };
        Ok(Zeroizing::new(data))
    }

    fn encrypt(self, key: &[u8; 32], iv: &[u8], data: &[u8]) -> Vec<u8> {
        const FITS: &str = "the sizes are right";
        match self {
            Self::Aes => cbc::Encryptor::<aes::Aes256>::new_from_slices(key, iv)
                .expect(FITS)
                .encrypt_padded_vec_mut::<Pkcs7>(data),
            Self::Twofish => cbc::Encryptor::<twofish::Twofish>::new_from_slices(key, iv)
                .expect(FITS)
                .encrypt_padded_vec_mut::<Pkcs7>(data),
            Self::ChaCha => {
                let mut data = data.to_vec();
                chacha(key, iv).apply_keystream(&mut data);
                data
            }
        }
    }
}

fn chacha(key: &[u8; 32], iv: &[u8]) -> chacha20::ChaCha20 {
    chacha20::ChaCha20::new_from_slices(key, iv).expect("the sizes are right")
}

/// What hides single values inside, one after the other
pub enum Stream {
    ChaCha(chacha20::ChaCha20),
    /// In KDBX 3
    Salsa(salsa20::Salsa20),
}

impl Stream {
    fn new(key: &[u8]) -> Self {
        let all = sha512(&[key]);
        let key: &[u8; 32] = all[..32].try_into().expect("it is long enough");
        Self::ChaCha(chacha(key, &all[32..44]))
    }

    fn old(key: &[u8]) -> Self {
        let iv = [0xe8, 0x30, 0x09, 0x4b, 0x97, 0x20, 0x5d, 0x2a];
        Self::Salsa(salsa20::Salsa20::new((&*sha256(&[key])).into(), &iv.into()))
    }

    fn apply(&mut self, bytes: &mut [u8]) {
        match self {
            Self::ChaCha(stream) => stream.apply_keystream(bytes),
            Self::Salsa(stream) => stream.apply_keystream(bytes),
        }
    }

    pub fn show(&mut self, text: &str) -> Zeroizing<String> {
        let bytes = self.show_bytes(text);
        Zeroizing::new(String::from_utf8_lossy(&bytes).into_owned())
    }

    /// The same for what isn't text, such as attachments
    pub fn show_bytes(&mut self, text: &str) -> Zeroizing<Vec<u8>> {
        let bytes = base64::prelude::BASE64_STANDARD.decode(text.trim());
        let mut bytes = Zeroizing::new(bytes.unwrap_or_default());
        self.apply(&mut bytes);
        bytes
    }

    pub fn hide(&mut self, text: &str) -> String {
        let mut bytes = Zeroizing::new(text.as_bytes().to_vec());
        self.apply(&mut bytes);
        base64::prelude::BASE64_STANDARD.encode(&*bytes)
    }
}

/// What a password, a key file or both are for the file
#[derive(Clone)]
pub struct Key(Zeroizing<[u8; 32]>);

impl Key {
    pub fn new(password: &str, file: Option<&[u8]>) -> Self {
        let password = sha256(&[password.as_bytes()]);
        let file = file.map(key_of_file);
        let file = file.as_ref().map_or(&[][..], |f| &f[..]);
        Self(sha256(&[&*password, file]))
    }

    pub fn is(&self, other: &Self) -> bool {
        use subtle::ConstantTimeEq;
        bool::from(self.0.ct_eq(&*other.0))
    }
}

fn from_hex(text: &str) -> Option<Vec<u8>> {
    let digits: Vec<u8> = text.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    let (pairs, []) = digits.as_chunks::<2>() else {
        return None;
    };
    let of = |d: u8| char::from(d).to_digit(16);
    let bytes = pairs
        .iter()
        .map(|[a, b]| Some((of(*a)? * 16 + of(*b)?) as u8));
    bytes.collect()
}

/// Key files can be of many kinds, and any other file is one, too.
fn key_of_file(file: &[u8]) -> Zeroizing<[u8; 32]> {
    let text = std::str::from_utf8(file).unwrap_or_default();
    if text.contains("<KeyFile>")
        && let Some((_, rest)) = text.split_once("<Data")
        && let Some((_, rest)) = rest.split_once('>')
        && let Some((data, _)) = rest.split_once("</Data>")
    {
        // Version 2 is hexadecimal, and version 1 is base64.
        let data = from_hex(data)
            .filter(|d| d.len() == 32)
            .or_else(|| base64::prelude::BASE64_STANDARD.decode(data.trim()).ok());
        if let Some(key) = data.and_then(|d| <[u8; 32]>::try_from(d).ok()) {
            return Zeroizing::new(key);
        }
    }
    let as_is = <[u8; 32]>::try_from(file).ok();
    let hex = || from_hex(text).and_then(|h| h.try_into().ok());
    let key = as_is.or_else(|| (file.len() == 64).then(hex)?);
    key.map_or_else(|| sha256(&[file]), Zeroizing::new)
}

/// A file with all that is needed to write it again
pub struct Container {
    pub cipher: Cipher,
    pub kdf: Kdf,
    minor: [u8; 2],
    is_compressed: bool,
    /// It was KDBX 3, in which attachments and times are in other places or look different.
    pub is_old: bool,
    /// Parts of the start that are kept as they are
    others: Vec<(u8, Vec<u8>)>,
    /// Attachments, with a byte before each
    pub files: Vec<Vec<u8>>,
    /// The key, once the slow part is done
    made: Option<(Key, Kdf, Zeroizing<[u8; 32]>)>,
}

/// The keys that a file is encrypted and signed with
struct Keys {
    cipher: Zeroizing<[u8; 32]>,
    signature: Zeroizing<[u8; 64]>,
}

impl Keys {
    fn new(seed: &[u8], made: &[u8; 32]) -> Self {
        Self {
            cipher: sha256(&[seed, made]),
            signature: sha512(&[seed, made, &[1]]),
        }
    }

    fn sign(&self, number: u64, parts: &[&[u8]]) -> Hmac<Sha256> {
        let key = sha512(&[&number.to_le_bytes(), &*self.signature]);
        let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(&*key).expect("any size is fine");
        parts.iter().for_each(|p| mac.update(p));
        mac
    }
}

pub fn unpack(data: &[u8]) -> Result<Secret> {
    let mut all = Zeroizing::new(Vec::new());
    let mut reader = flate2::read::GzDecoder::new(data).take(MOST_CONTENT + 1);
    reader
        .read_to_end(&mut all)
        .map_err(|_| Error::Broken(tr!("invalid compression")))?;
    if all.len() as u64 > MOST_CONTENT {
        return Err(Error::Unknown(tr!("This file is too large.")));
    }
    Ok(all)
}

impl Container {
    pub fn new() -> Self {
        Self {
            cipher: Cipher::Aes,
            kdf: Kdf::new(),
            minor: [0, 0],
            is_compressed: true,
            is_old: false,
            others: Vec::new(),
            files: Vec::new(),
            made: None,
        }
    }

    /// A new password has another salt.
    pub fn renew(&mut self) {
        match &mut self.kdf {
            Kdf::Argon2 { salt, .. } => *salt = random::bytes::<32>().to_vec(),
            Kdf::Aes { seed, .. } => *seed = random::bytes(),
        }
        self.made = None;
    }

    fn make(&mut self, key: &Key) -> Result<Zeroizing<[u8; 32]>> {
        if let Some((known, kdf, made)) = &self.made
            && *known.0 == *key.0
            && *kdf == self.kdf
        {
            return Ok(made.clone());
        }
        let made = self.kdf.key(&key.0)?;
        self.made = Some((key.clone(), self.kdf.clone(), made.clone()));
        Ok(made)
    }

    /// Returns the XML, and what values in it are hidden with. `before` is the same file, as it was
    /// read the last time, which makes it faster.
    pub fn read(bytes: &[u8], key: &Key, before: Option<&Self>) -> Result<(Self, Secret, Stream)> {
        let mut input = Input(bytes);
        if input.take(8)? != SIGNATURE {
            return Err(Error::Broken(tr!("it isn’t a KeePass file")));
        }
        let minor = input.array()?;
        match input.array()? {
            [4, 0] => {}
            [3, 0] => return Self::read_old(input, key),
            [major, _] if major > 4 => {
                return Err(Error::Unknown(tr!(
                    "This file is from a newer version of KeePass, which isn’t supported."
                )));
            }
            _ => {
                return Err(Error::Unknown(tr!(
                    "This file is from a very old version of KeePass, which isn’t supported."
                )));
            }
        }
        let mut file = Self::new();
        file.minor = minor;
        let (mut cipher, mut seed, mut iv, mut kdf) = (None, None, None, None);
        loop {
            let [kind] = input.array()?;
            let length = input.length()?;
            let data = input.take(length)?;
            match kind {
                0 => break,
                2 => cipher = Some(data),
                3 => file.is_compressed = data.first() == Some(&1),
                4 => seed = Some(data),
                7 => iv = Some(data),
                11 => kdf = Some(Kdf::read(data)?),
                _ => file.others.push((kind, data.to_vec())),
            }
        }
        let start = &bytes[..bytes.len() - input.0.len()];
        let missing = Error::Broken(tr!("invalid header"));
        let (Some(cipher), Some(seed), Some(iv), Some(kdf)) = (cipher, seed, iv, kdf) else {
            return Err(missing);
        };
        file.cipher = Cipher::read(cipher)?;
        file.kdf = kdf;
        if *input.take(32)? != sha256(&[start])[..] {
            return Err(missing);
        }
        file.made = before.and_then(|b| b.made.clone());
        let made = file.make(key)?;
        let keys = Keys::new(seed, &made);
        let signature = input.take(32)?;
        let mac = keys.sign(u64::MAX, &[start]);
        mac.verify_slice(signature).map_err(|_| Error::WrongKey)?;

        let mut data = Vec::new();
        for number in 0u64.. {
            let signature = input.take(32)?;
            let length = input.length()?;
            let block = input.take(length)?;
            let parts: [&[u8]; 3] = [&number.to_le_bytes(), &(length as u32).to_le_bytes(), block];
            let mac = keys.sign(number, &parts);
            mac.verify_slice(signature)
                .map_err(|_| Error::Broken(tr!("its contents were altered")))?;
            if block.is_empty() {
                break;
            }
            data.extend(block);
        }
        let mut data = file.cipher.decrypt(&keys.cipher, iv, &data)?;
        if file.is_compressed {
            data = unpack(&data)?;
        }

        let mut input = Input(&data);
        let (mut stream, mut stream_key) = (0, Secret::default());
        loop {
            let [kind] = input.array()?;
            let length = input.length()?;
            let data = input.take(length)?;
            match kind {
                0 => break,
                1 => stream = data.first().copied().unwrap_or(0),
                2 => stream_key = Zeroizing::new(data.to_vec()),
                3 => file.files.push(data.to_vec()),
                _ => {}
            }
        }
        if stream != 3 {
            return Err(Error::Unknown(tr!(
                "This file protects its passwords in an unsupported way."
            )));
        }
        let xml = Zeroizing::new(input.0.to_vec());
        Ok((file, xml, Stream::new(&stream_key)))
    }

    /// KDBX 3, after its version. It gets a better key when it is written.
    fn read_old(mut input: Input<'_>, key: &Key) -> Result<(Self, Secret, Stream)> {
        let mut parts = [&[][..]; 11];
        loop {
            let [kind] = input.array()?;
            let length = usize::from(u16::from_le_bytes(input.array()?));
            let data = input.take(length)?;
            if kind == 0 {
                break;
            }
            if let Some(part) = parts.get_mut(usize::from(kind)) {
                *part = data;
            }
        }
        let missing = |_| Error::Broken(tr!("invalid header"));
        let mut file = Self::new();
        file.is_old = true;
        file.cipher = Cipher::read(parts[2])?;
        let kdf = Kdf::Aes {
            seed: parts[5].try_into().map_err(missing)?,
            rounds: u64::from_le_bytes(parts[6].try_into().map_err(missing)?),
        };
        if parts[10] != [2, 0, 0, 0] {
            return Err(Error::Unknown(tr!(
                "This file protects its passwords in an unsupported way."
            )));
        }
        let made = kdf.key(&key.0)?;
        // What the password is wrong for looks like this.
        let cipher = sha256(&[parts[4], &*made]);
        let data = file.cipher.decrypt(&cipher, parts[7], input.0);
        let data = data.map_err(|_| Error::WrongKey)?;
        let mut input = Input(&data);
        if parts[9].is_empty() || input.take(parts[9].len()) != Ok(parts[9]) {
            return Err(Error::WrongKey);
        }
        let mut xml = Secret::default();
        loop {
            input.array::<4>()?;
            let hash = input.take(32)?;
            let length = input.length()?;
            if length == 0 {
                break;
            }
            let block = input.take(length)?;
            if sha256(&[block])[..] != *hash {
                return Err(Error::Broken(tr!("its contents were altered")));
            }
            xml.extend(block);
        }
        if parts[3].first() == Some(&1) {
            xml = unpack(&xml)?;
        }
        Ok((file, xml, Stream::old(parts[8])))
    }

    /// `xml` writes what is in it, with the stream for what has to be hidden.
    pub fn write(&mut self, key: &Key, xml: impl FnOnce(&mut Stream) -> Secret) -> Result<Vec<u8>> {
        fn part(out: &mut Vec<u8>, kind: u8, data: &[u8]) {
            out.push(kind);
            out.extend((data.len() as u32).to_le_bytes());
            out.extend(data);
        }
        let seed: [u8; 32] = random::bytes();
        let iv = &random::bytes::<16>()[..self.cipher.iv_size()];
        let mut out = SIGNATURE.to_vec();
        out.extend(self.minor);
        out.extend([4, 0]);
        let cipher = match self.cipher {
            Cipher::Aes => AES,
            Cipher::Twofish => TWOFISH,
            Cipher::ChaCha => CHACHA,
        };
        part(&mut out, 2, &cipher);
        part(&mut out, 3, &u32::from(self.is_compressed).to_le_bytes());
        part(&mut out, 4, &seed);
        part(&mut out, 7, iv);
        part(&mut out, 11, &self.kdf.write());
        for (kind, data) in &self.others {
            part(&mut out, *kind, data);
        }
        part(&mut out, 0, b"\r\n\r\n");
        let made = self.make(key)?;
        let keys = Keys::new(&seed, &made);
        let signature = keys.sign(u64::MAX, &[&out]).finalize().into_bytes();
        let hash = sha256(&[&out]);
        out.extend(*hash);
        out.extend(signature);

        let stream_key = Zeroizing::new(random::bytes::<64>());
        let mut inner = Secret::default();
        part(&mut inner, 1, &3u32.to_le_bytes());
        part(&mut inner, 2, &*stream_key);
        for file in &self.files {
            part(&mut inner, 3, file);
        }
        part(&mut inner, 0, &[]);
        inner.extend(&*xml(&mut Stream::new(&*stream_key)));
        if self.is_compressed {
            let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
            const MEMORY: &str = "writing to memory works";
            gz.write_all(&inner).expect(MEMORY);
            let packed = gz.finish().expect(MEMORY);
            inner.zeroize();
            inner = Zeroizing::new(packed);
        }
        let data = self.cipher.encrypt(&keys.cipher, iv, &inner);
        for (number, block) in data.chunks(BLOCK).chain([&[][..]]).enumerate() {
            let number = number as u64;
            let length = (block.len() as u32).to_le_bytes();
            let mac = keys.sign(number, &[&number.to_le_bytes(), &length, block]);
            out.extend(mac.finalize().into_bytes());
            out.extend(length);
            out.extend(block);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn quick() -> Kdf {
        match Kdf::new() {
            Kdf::Argon2 { salt, .. } => Kdf::Argon2 {
                is_id: true,
                salt,
                lanes: 1,
                memory: 64 << 10,
                rounds: 1,
                version: 0x13,
                key: Vec::new(),
                data: Vec::new(),
            },
            other => other,
        }
    }

    #[test]
    fn what_was_written_can_be_read() {
        let key = Key::new("geheim", None);
        let aes = Kdf::Aes {
            seed: random::bytes(),
            rounds: 100,
        };
        for (cipher, kdf) in [
            (Cipher::Aes, quick()),
            (Cipher::ChaCha, aes),
            (Cipher::Twofish, quick()),
        ] {
            let mut file = Container::new();
            (file.cipher, file.kdf) = (cipher, kdf);
            file.files.push(b"\x01attached".to_vec());
            let mut hidden = String::new();
            let bytes = file
                .write(&key, |stream| {
                    hidden = stream.hide("päss");
                    Zeroizing::new(vec![b'x'; 2_000_000])
                })
                .unwrap();
            let (again, xml, mut stream) = Container::read(&bytes, &key, None).unwrap();
            assert_eq!((again.cipher, &again.kdf), (cipher, &file.kdf));
            assert_eq!((xml.len(), &again.files), (2_000_000, &file.files));
            assert_eq!(*stream.show(&hidden), "päss");

            let wrong = Container::read(&bytes, &Key::new("falsch", None), None);
            assert_eq!(wrong.err(), Some(Error::WrongKey));
            let mut changed = bytes.clone();
            let at = changed.len() - 100;
            changed[at] ^= 1;
            let changed = Container::read(&changed, &key, None);
            assert!(matches!(changed.err(), Some(Error::Broken(_))));
            for end in [0, 7, 11, 100, bytes.len() - 1] {
                assert!(Container::read(&bytes[..end], &key, None).is_err());
            }
        }
    }

    #[test]
    fn kinds_of_key_files() {
        let bytes: [u8; 32] = std::array::from_fn(|i| i as u8);
        let hex: String = bytes.iter().map(|b| format!("{b:02X}")).collect();
        let v2 = format!(
            "<?xml version=\"1.0\"?><KeyFile><Meta><Version>2.0</Version></Meta><Key>\
             <Data Hash=\"x\">\n {} \n {}</Data></Key></KeyFile>",
            &hex[..32],
            &hex[32..]
        );
        let base64 = base64::prelude::BASE64_STANDARD.encode(bytes);
        let v1 = format!("<KeyFile><Key><Data>{base64}</Data></Key></KeyFile>");
        for file in [&bytes[..], hex.as_bytes(), v2.as_bytes(), v1.as_bytes()] {
            assert_eq!(*key_of_file(file), bytes);
        }
        assert_eq!(key_of_file(b"a picture"), sha256(&[b"a picture"]));
    }
}
