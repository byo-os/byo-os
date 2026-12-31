//! Single operations, and the bytes that they are signed and hashed as:
//!
//! ```text
//! version u8 = 1 · kind u8 · parents: count u8, 32 bytes each, ascending
//! author: 0 device or 1 recovery key, 32 bytes · payload: length u32, then what the kind says · signature: length u16, with its suite
//! ```
//!
//! The author is only named by its ID. Which key that is, and whether the signature is right, depends on the operations before.

use serde::{Deserialize, Serialize};

use super::{LARGEST_OPERATION, LARGEST_SIGNED};
use crate::keys::{
    self, BoxPublic, DeviceKeys, RecoveryKey, RecoveryPublic, RecoverySign, SignPublic, Signature,
    TransportProof, TransportSecret,
};
use crate::wire::{Reader, Writer};
use crate::{
    AccountId, BoxId, DeviceId, Error, GroupId, OpHash, Result, TransportId, base64ed, is_plain,
    plain_name,
};

const VERSION: u8 = 1;
const PURPOSE: &str = "byo-account-v1";
const CERTIFICATE: &str = "byo-certificate-v1";
const TRANSPORT: &str = "byo-transport-v1";
const NEW_KEY: &str = "byo-new-key-v1";
/// Public keys have less than 3 KB, wrapped keys less than 2.
const LONGEST_KEY: usize = 4 << 10;
const LONGEST_WRAPPED: usize = 4 << 10;
const MOST_SERVERS: usize = 4;

/// What devices can be. Others are possible, for later versions.
pub const KINDS: [&str; 6] = ["laptop", "desktop", "phone", "tablet", "tv", "server"];

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Info {
    pub name: String,
    pub kind: String,
    pub system: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub id: DeviceId,
    pub sign: SignPublic,
    pub transport: TransportId,
    pub box_key: BoxPublic,
    pub name: String,
    pub kind: String,
    pub system: String,
    /// Used by several people, such as a TV: it can’t change the account, and has no key of it.
    pub shared: bool,
    pub added: Added,
}

/// How a device came into the account. It doesn’t say that itself: the log shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Added {
    /// It has made the account.
    First,
    Device(DeviceId),
    Recovery,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Server {
    /// Such as `example.org`, also with a port.
    pub host: String,
    /// The address of the relay for others, if it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relay: Option<String>,
    /// The key of its connections.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<TransportId>,
}

/// What can be changed about a device by any other one. Nothing means that it stays.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Change {
    pub name: Option<String>,
    pub kind: Option<String>,
    pub system: Option<String>,
    pub shared: Option<bool>,
}

pub(crate) fn fits_name(name: &str) -> bool {
    is_plain(name)
}

fn fits_kind(kind: &str) -> bool {
    (1..=16).contains(&kind.len())
        && kind
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte == b'-')
}

fn fits_system(system: &str) -> bool {
    system.is_empty() || is_plain(system)
}

impl Server {
    fn fits(&self) -> bool {
        let host = (1..=253).contains(&self.host.len())
            && self.host.bytes().all(|byte| {
                byte.is_ascii_lowercase() || byte.is_ascii_digit() || b".-:[]".contains(&byte)
            });
        let relay = self.relay.as_deref().is_none_or(is_relay);
        host && relay
    }
}

/// The server of `byo-devices-server try`, for trying things out on one computer. It is the only one without encryption, as nothing
/// that goes there leaves the computer. `localhost` is what people call it.
pub const TRIAL: &str = "http://127.0.0.1:7840";
pub const TRIAL_HOST: &str = "localhost";

/// The address of a server that people have named
pub fn url_of(host: &str) -> String {
    match host {
        TRIAL_HOST => TRIAL.to_owned(),
        host => format!("https://{host}"),
    }
}

/// Addresses of relays: `https://` or [`TRIAL`], and nothing that could end a quoted text somewhere.
pub fn is_relay(address: &str) -> bool {
    let is_trial = address.strip_suffix('/').unwrap_or(address) == TRIAL;
    let is_secure = address
        .strip_prefix("https://")
        .is_some_and(|rest| !rest.is_empty());
    let is_fine = |byte: u8| byte.is_ascii_graphic() && !b"\"'\\<>`".contains(&byte);
    address.len() <= 512 && (is_trial || is_secure) && address.bytes().all(is_fine)
}

/// Into what a device wants to come. As it is signed, nobody can put it anywhere else.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Aim {
    /// An account that it makes itself.
    New,
    /// An account in this era, whose devices have to add it.
    Era(OpHash),
    /// The era that it begins itself after this one, with the recovery key.
    After(OpHash),
    /// None yet: it asks for a piece of the recovery key.
    Help,
}

/// What a new device signs with both of its keys: who it is, and that it wants to be in this account. So nobody can add the device or the
/// connection of someone else.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Certificate {
    account: AccountId,
    aim: Aim,
    device: Device,
    by_sign: Signature,
    by_transport: TransportProof,
}

impl Certificate {
    /// To be added to an account by one of its devices. `era` is `State::era` of that one.
    pub fn new(keys: &DeviceKeys, info: &Info, account: &AccountId, era: &OpHash) -> Result<Self> {
        Self::aimed(keys, info, account, Aim::Era(*era))
    }

    pub(crate) fn aimed(
        keys: &DeviceKeys,
        info: &Info,
        account: &AccountId,
        aim: Aim,
    ) -> Result<Self> {
        let device = Device {
            id: keys.id(),
            sign: keys.sign.public().clone(),
            transport: keys.transport.id(),
            box_key: keys.box_key.public().clone(),
            name: plain_name(&info.name),
            kind: info.kind.clone(),
            system: plain_name(&info.system),
            shared: false,
            added: Added::First,
        };
        let signed = Self::signed(account, aim, &device);
        let made = Self {
            account: *account,
            aim,
            by_sign: keys.sign.sign(CERTIFICATE, &signed),
            by_transport: keys.transport.prove(CERTIFICATE, &signed),
            device,
        };
        made.check()?;
        Ok(made)
    }

    fn signed(account: &AccountId, aim: Aim, device: &Device) -> Vec<u8> {
        let mut signed = Writer::default();
        signed.raw(&account.0);
        write_aim(&mut signed, aim);
        for part in [device.id.0, device.transport.0, device.box_key.id().0] {
            signed.raw(&part);
        }
        signed.0
    }

    pub fn device(&self) -> &Device {
        &self.device
    }

    pub fn account(&self) -> &AccountId {
        &self.account
    }

    pub(crate) fn aim(&self) -> Aim {
        self.aim
    }

    /// Whether the ID is that of the key. After an exchange of keys it isn't, and only the log can tell whose key it is.
    pub fn is_first(&self) -> bool {
        self.device.sign.id() == self.device.id
    }

    /// Whether the device has signed this. If it isn't `is_first`, the ID still can be that of someone else.
    pub fn check(&self) -> Result<()> {
        if !fits_name(&self.device.name) {
            return Err(Error::Name);
        }
        if !fits_kind(&self.device.kind) || !fits_system(&self.device.system) {
            return Err(Error::Malformed("a device"));
        }
        let signed = Self::signed(&self.account, self.aim, &self.device);
        let right = self.device.sign.verify(CERTIFICATE, &signed, &self.by_sign)
            && keys::is_proven(
                &self.device.transport,
                CERTIFICATE,
                &signed,
                &self.by_transport,
            );
        if right { Ok(()) } else { Err(Error::Signature) }
    }

    fn write(&self, to: &mut Writer) {
        to.raw(&self.account.0);
        write_aim(to, self.aim);
        to.raw(&self.device.id.0);
        to.bytes(self.device.sign.as_bytes());
        to.raw(&self.device.transport.0);
        to.bytes(self.device.box_key.as_bytes());
        to.bytes(self.device.name.as_bytes());
        to.bytes(self.device.kind.as_bytes());
        to.bytes(self.device.system.as_bytes());
        to.bytes(self.by_sign.as_bytes());
        to.raw(&self.by_transport.0);
    }

    /// The signatures aren't checked by this.
    fn read(from: &mut Reader) -> Result<Self> {
        let account = AccountId(from.array()?);
        let aim = read_aim(from)?;
        let device = Device {
            id: DeviceId(from.array()?),
            sign: SignPublic::from_bytes(from.bytes(LONGEST_KEY)?)?,
            transport: TransportId(from.array()?),
            box_key: BoxPublic::from_bytes(from.bytes(LONGEST_KEY)?)?,
            name: from.text(256)?,
            kind: from.text(16)?,
            system: from.text(256)?,
            shared: false,
            added: Added::First,
        };
        Ok(Self {
            account,
            aim,
            device,
            by_sign: read_signature(from)?,
            by_transport: TransportProof(from.array()?),
        })
    }
}

impl From<Certificate> for String {
    fn from(certificate: Certificate) -> String {
        let mut to = Writer::default();
        certificate.write(&mut to);
        base64ed::text(&to.0)
    }
}

impl TryFrom<String> for Certificate {
    type Error = Error;

    fn try_from(text: String) -> Result<Self> {
        let bytes = base64ed::bytes(&text).ok_or(Error::Malformed("a certificate"))?;
        let mut from = Reader::new(&bytes, "a certificate");
        let read = Self::read(&mut from)?;
        from.end()?;
        read.check()?;
        Ok(read)
    }
}

fn write_aim(to: &mut Writer, aim: Aim) {
    match aim {
        Aim::New => to.u8(0),
        Aim::Era(era) => {
            to.u8(1);
            to.raw(&era.0);
        }
        Aim::After(era) => {
            to.u8(2);
            to.raw(&era.0);
        }
        Aim::Help => to.u8(3),
    }
}

fn read_aim(from: &mut Reader) -> Result<Aim> {
    Ok(match from.u8()? {
        0 => Aim::New,
        1 => Aim::Era(OpHash(from.array()?)),
        2 => Aim::After(OpHash(from.array()?)),
        3 => Aim::Help,
        _ => return Err(from.wrong()),
    })
}

fn read_signature(from: &mut Reader) -> Result<Signature> {
    Signature::from_bytes(from.bytes(usize::from(u16::MAX))?)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Author {
    pub key: DeviceId,
    pub recovery: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// The account of the certificate is zero, as it doesn't exist before this.
    Genesis {
        recovery: RecoveryPublic,
        device: Certificate,
        name: String,
        time: u64,
    },
    Add {
        device: Certificate,
        shared: bool,
    },
    /// Which devices, in order, and the last operation of each that still counts.
    Remove(Vec<(DeviceId, Option<OpHash>)>),
    /// Only the device itself can change its keys, and the new ones show that they are its own.
    Update {
        device: DeviceId,
        change: Change,
        transport: Option<(TransportId, TransportProof)>,
        sign: Option<(SignPublic, Signature)>,
        box_key: Option<BoxPublic>,
    },
    Servers(Vec<Server>),
    /// `wrapped` is sorted by whom it is for. `previous` is the key before, sealed with this one.
    Key {
        generation: u32,
        check: [u8; 32],
        wrapped: Vec<(BoxId, Vec<u8>)>,
        previous: Option<Vec<u8>>,
    },
    Recovery(RecoveryPublic),
    Name(String),
    /// Signed with the recovery key: a new era, which begins with this device alone and with another recovery key.
    Recover {
        recovery: RecoveryPublic,
        device: Certificate,
        time: u64,
    },
    /// “This Wasn’t Me”: the device doesn't want to be in that era. It decides nothing for others, but they see it.
    Refuse(OpHash),
    /// This is the account of a child in that group, for all of its devices. The group itself says when that is over.
    Managed(GroupId),
    /// From a later version. It is kept and sent on, but does nothing here.
    Unknown {
        kind: u8,
        payload: Vec<u8>,
    },
}

/// A new transport key signs whose it is.
pub fn prove_transport(
    new: &TransportSecret,
    account: &AccountId,
    device: &DeviceId,
) -> TransportProof {
    new.prove(TRANSPORT, &[account.0, device.0].concat())
}

pub fn is_transport_proven(
    new: &TransportId,
    proof: &TransportProof,
    account: &AccountId,
    device: &DeviceId,
) -> bool {
    keys::is_proven(new, TRANSPORT, &[account.0, device.0].concat(), proof)
}

/// So does a new one for signing.
pub fn prove_sign(new: &DeviceKeys, account: &AccountId) -> Signature {
    new.sign.sign(NEW_KEY, &[account.0, new.id().0].concat())
}

pub fn is_sign_proven(
    new: &SignPublic,
    proof: &Signature,
    account: &AccountId,
    device: &DeviceId,
) -> bool {
    new.verify(NEW_KEY, &[account.0, device.0].concat(), proof)
}

fn write_recovery(to: &mut Writer, public: &RecoveryPublic) {
    to.bytes(public.sign.as_bytes());
    to.bytes(public.box_key.as_bytes());
}

fn read_recovery(from: &mut Reader) -> Result<RecoveryPublic> {
    Ok(RecoveryPublic {
        sign: RecoverySign::from_bytes(from.bytes(LONGEST_KEY)?)?,
        box_key: BoxPublic::from_bytes(from.bytes(LONGEST_KEY)?)?,
    })
}

impl Action {
    fn kind(&self) -> u8 {
        match self {
            Action::Genesis { .. } => 0,
            Action::Add { .. } => 1,
            Action::Remove(_) => 2,
            Action::Update { .. } => 3,
            Action::Servers(_) => 4,
            Action::Key { .. } => 5,
            Action::Recovery(_) => 6,
            Action::Name(_) => 7,
            Action::Recover { .. } => 8,
            Action::Refuse(_) => 9,
            Action::Managed(_) => 10,
            Action::Unknown { kind, .. } => *kind,
        }
    }

    fn write(&self, to: &mut Writer) {
        match self {
            Action::Genesis {
                recovery,
                device,
                name,
                time,
            } => {
                write_recovery(to, recovery);
                device.write(to);
                to.bytes(name.as_bytes());
                to.u64(*time);
            }
            Action::Add { device, shared } => {
                device.write(to);
                to.flag(*shared);
            }
            Action::Remove(devices) => {
                to.u8(u8::try_from(devices.len()).unwrap_or(u8::MAX));
                for (device, last) in devices {
                    to.raw(&device.0);
                    to.maybe(last.as_ref(), |to, last| to.raw(&last.0));
                }
            }
            Action::Update {
                device,
                change,
                transport,
                sign,
                box_key,
            } => {
                to.raw(&device.0);
                to.maybe(change.name.as_deref(), |to, name| to.bytes(name.as_bytes()));
                to.maybe(change.kind.as_deref(), |to, kind| to.bytes(kind.as_bytes()));
                to.maybe(change.system.as_deref(), |to, system| {
                    to.bytes(system.as_bytes())
                });
                to.maybe(change.shared.as_ref(), |to, shared| to.flag(*shared));
                to.maybe(transport.as_ref(), |to, (key, proof)| {
                    to.raw(&key.0);
                    to.raw(&proof.0);
                });
                to.maybe(sign.as_ref(), |to, (key, proof)| {
                    to.bytes(key.as_bytes());
                    to.bytes(proof.as_bytes());
                });
                to.maybe(box_key.as_ref(), |to, key| to.bytes(key.as_bytes()));
            }
            Action::Servers(servers) => {
                to.u8(u8::try_from(servers.len()).unwrap_or(u8::MAX));
                for server in servers {
                    to.bytes(server.host.as_bytes());
                    to.maybe(server.relay.as_deref(), |to, relay| {
                        to.bytes(relay.as_bytes())
                    });
                    to.maybe(server.key.as_ref(), |to, key| to.raw(&key.0));
                }
            }
            Action::Key {
                generation,
                check,
                wrapped,
                previous,
            } => {
                to.u32(*generation);
                to.raw(check);
                to.u8(u8::try_from(wrapped.len()).unwrap_or(u8::MAX));
                for (whom, sealed) in wrapped {
                    to.raw(&whom.0);
                    to.bytes(sealed);
                }
                to.maybe(previous.as_deref(), |to, previous| to.bytes(previous));
            }
            Action::Recovery(public) => write_recovery(to, public),
            Action::Name(name) => to.bytes(name.as_bytes()),
            Action::Recover {
                recovery,
                device,
                time,
            } => {
                write_recovery(to, recovery);
                device.write(to);
                to.u64(*time);
            }
            Action::Refuse(era) => to.raw(&era.0),
            Action::Managed(group) => to.raw(&group.0),
            Action::Unknown { payload, .. } => to.raw(payload),
        }
    }

    fn read(kind: u8, payload: &[u8]) -> Result<Self> {
        let mut from = Reader::new(payload, "an operation");
        let action = match kind {
            0 => Action::Genesis {
                recovery: read_recovery(&mut from)?,
                device: Certificate::read(&mut from)?,
                name: from.text(256)?,
                time: from.u64()?,
            },
            1 => Action::Add {
                device: Certificate::read(&mut from)?,
                shared: from.flag()?,
            },
            2 => {
                let mut devices = Vec::new();
                for _ in 0..from.u8()? {
                    devices.push((
                        DeviceId(from.array()?),
                        from.maybe(|from| from.array().map(OpHash))?,
                    ));
                }
                Action::Remove(devices)
            }
            3 => Action::Update {
                device: DeviceId(from.array()?),
                change: Change {
                    name: from.maybe(|from| from.text(256))?,
                    kind: from.maybe(|from| from.text(16))?,
                    system: from.maybe(|from| from.text(256))?,
                    shared: from.maybe(Reader::flag)?,
                },
                transport: from.maybe(|from| {
                    Ok((TransportId(from.array()?), TransportProof(from.array()?)))
                })?,
                sign: from.maybe(|from| {
                    Ok((
                        SignPublic::from_bytes(from.bytes(LONGEST_KEY)?)?,
                        read_signature(from)?,
                    ))
                })?,
                box_key: from.maybe(|from| BoxPublic::from_bytes(from.bytes(LONGEST_KEY)?))?,
            },
            4 => {
                let mut servers = Vec::new();
                for _ in 0..from.u8()? {
                    servers.push(Server {
                        host: from.text(253)?,
                        relay: from.maybe(|from| from.text(512))?,
                        key: from.maybe(|from| from.array().map(TransportId))?,
                    });
                }
                Action::Servers(servers)
            }
            5 => {
                let (generation, check) = (from.u32()?, from.array()?);
                let mut wrapped = Vec::new();
                for _ in 0..from.u8()? {
                    wrapped.push((BoxId(from.array()?), from.bytes(LONGEST_WRAPPED)?.to_vec()));
                }
                Action::Key {
                    generation,
                    check,
                    wrapped,
                    previous: from.maybe(|from| from.bytes(LONGEST_WRAPPED).map(<[u8]>::to_vec))?,
                }
            }
            6 => Action::Recovery(read_recovery(&mut from)?),
            7 => Action::Name(from.text(256)?),
            8 => Action::Recover {
                recovery: read_recovery(&mut from)?,
                device: Certificate::read(&mut from)?,
                time: from.u64()?,
            },
            9 => Action::Refuse(OpHash(from.array()?)),
            10 => Action::Managed(GroupId(from.array()?)),
            _ => Action::Unknown {
                kind,
                payload: from.rest().to_vec(),
            },
        };
        from.end()?;
        Ok(action)
    }

    /// What can be said without knowing the rest of the log.
    fn check(&self) -> Result<()> {
        match self {
            Action::Genesis { device, name, .. } => {
                device.check()?;
                if device.account != AccountId([0; 32])
                    || device.aim != Aim::New
                    || !device.is_first()
                {
                    return Err(Error::WrongAccount);
                }
                if !fits_name(name) {
                    return Err(Error::Name);
                }
            }
            Action::Add { device, .. } | Action::Recover { device, .. } => device.check()?,
            Action::Update { change, .. } => {
                if !change.name.as_deref().is_none_or(fits_name) {
                    return Err(Error::Name);
                }
                if !change.kind.as_deref().is_none_or(fits_kind)
                    || !change.system.as_deref().is_none_or(fits_system)
                {
                    return Err(Error::Malformed("a device"));
                }
            }
            Action::Servers(servers) => {
                if servers.len() > MOST_SERVERS || !servers.iter().all(Server::fits) {
                    return Err(Error::Malformed("a server"));
                }
            }
            Action::Key {
                generation,
                wrapped,
                ..
            } => {
                let sorted = wrapped.is_sorted_by(|(one, _), (two, _)| one < two);
                if *generation == 0 || wrapped.is_empty() || !sorted {
                    return Err(Error::Malformed("a key"));
                }
            }
            Action::Remove(devices) => {
                if devices.is_empty() || !devices.is_sorted_by(|(one, _), (two, _)| one < two) {
                    return Err(Error::Malformed("a device"));
                }
            }
            Action::Name(name) if !fits_name(name) => return Err(Error::Name),
            Action::Recovery(_)
            | Action::Name(_)
            | Action::Refuse(_)
            | Action::Managed(_)
            | Action::Unknown { .. } => {}
        }
        Ok(())
    }
}

/// Who signs an operation. The recovery key takes about a second for each.
pub enum Signer<'a> {
    Device(&'a DeviceKeys),
    Recovery(&'a RecoveryKey),
}

/// An operation as it was read. Until `check` was called, it can be from anyone.
#[derive(Clone, Debug)]
pub struct Signed {
    pub hash: OpHash,
    pub bytes: Vec<u8>,
    pub parents: Vec<OpHash>,
    pub author: Author,
    pub action: Action,
    signature: Signature,
    /// How many of the bytes are signed.
    covered: usize,
}

/// The key that an author has at that point of the log.
pub enum AuthorKey<'a> {
    Device(&'a SignPublic),
    Recovery(&'a RecoverySign),
}

impl Signed {
    pub fn new(by: &Signer, mut parents: Vec<OpHash>, action: Action) -> Result<Self> {
        action.check()?;
        parents.sort();
        parents.dedup();
        let author = match by {
            Signer::Device(keys) => Author {
                key: keys.id(),
                recovery: false,
            },
            Signer::Recovery(key) => Author {
                key: key.public().sign.id(),
                recovery: true,
            },
        };
        let mut to = Writer::default();
        to.u8(VERSION);
        to.u8(action.kind());
        to.u8(u8::try_from(parents.len()).map_err(|_| Error::Full)?);
        for parent in &parents {
            to.raw(&parent.0);
        }
        to.flag(author.recovery);
        to.raw(&author.key.0);
        let mut payload = Writer::default();
        action.write(&mut payload);
        to.u32(u32::try_from(payload.0.len()).map_err(|_| Error::TooLarge)?);
        to.raw(&payload.0);
        let covered = to.0.len();
        if covered > LARGEST_OPERATION {
            return Err(Error::TooLarge);
        }
        let signature = match by {
            Signer::Device(keys) => keys.sign.sign(PURPOSE, &to.0),
            Signer::Recovery(key) => key.sign(PURPOSE, &to.0),
        };
        to.bytes(signature.as_bytes());
        Ok(Self {
            hash: OpHash(*blake3::hash(&to.0).as_bytes()),
            bytes: to.0,
            parents,
            author,
            action,
            signature,
            covered,
        })
    }

    pub fn read(bytes: &[u8]) -> Result<Self> {
        if bytes.len() > LARGEST_SIGNED {
            return Err(Error::TooLarge);
        }
        let mut from = Reader::new(bytes, "an operation");
        if from.u8()? != VERSION {
            return Err(Error::Newer);
        }
        let kind = from.u8()?;
        let mut parents = Vec::new();
        for _ in 0..from.u8()? {
            parents.push(OpHash(from.array()?));
        }
        if !parents.is_sorted_by(|one, two| one < two) || parents.is_empty() != (kind == 0) {
            return Err(from.wrong());
        }
        let recovery = from.flag()?;
        let author = Author {
            key: DeviceId(from.array()?),
            recovery,
        };
        let length = from.u32()? as usize;
        let payload = from.raw(length)?;
        let covered = 1 + 1 + 1 + 32 * parents.len() + 1 + 32 + 4 + length;
        if covered > LARGEST_OPERATION {
            return Err(Error::TooLarge);
        }
        let signature = read_signature(&mut from)?;
        from.end()?;
        // Only the recovery key has such long ones.
        if signature.is_of_recovery() != recovery {
            return Err(Error::Signature);
        }
        let action = Action::read(kind, payload)?;
        Ok(Self {
            hash: OpHash(*blake3::hash(bytes).as_bytes()),
            bytes: bytes.to_vec(),
            parents,
            author,
            action,
            signature,
            covered,
        })
    }

    /// Whether it was signed with this key, and makes sense by itself.
    pub fn check(&self, key: &AuthorKey) -> Result<()> {
        let signed = &self.bytes[..self.covered];
        // Before anything else is looked at, as most that is wrong is wrong here.
        let right = match key {
            AuthorKey::Device(key) => {
                !self.author.recovery && key.verify(PURPOSE, signed, &self.signature)
            }
            AuthorKey::Recovery(key) => {
                self.author.recovery
                    && key.id() == self.author.key
                    && key.verify(PURPOSE, signed, &self.signature)
            }
        };
        if !right {
            return Err(Error::Signature);
        }
        self.action.check()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(name: &str) -> Info {
        Info {
            name: name.into(),
            kind: "laptop".into(),
            system: "Linux".into(),
        }
    }

    #[test]
    fn all_kinds_can_be_read_again() {
        let keys = DeviceKeys::generate();
        let account = AccountId([9; 32]);
        let device = Certificate::new(&keys, &info("One"), &account, &OpHash([7; 32])).unwrap();
        let recovery = RecoveryKey::generate().public();
        let hash = OpHash([4; 32]);
        let actions = [
            Action::Genesis {
                recovery: recovery.clone(),
                device: Certificate::aimed(&keys, &info("One"), &AccountId([0; 32]), Aim::New)
                    .unwrap(),
                name: "Ana".into(),
                time: 12,
            },
            Action::Add {
                device: device.clone(),
                shared: true,
            },
            Action::Remove(vec![(keys.id(), None)]),
            Action::Remove(vec![
                (DeviceId([0; 32]), Some(hash)),
                (keys.id(), Some(hash)),
            ]),
            Action::Update {
                device: keys.id(),
                change: Change {
                    name: Some("Two".into()),
                    kind: Some("tv".into()),
                    system: Some(String::new()),
                    shared: Some(true),
                },
                transport: Some((
                    keys.transport.id(),
                    prove_transport(&keys.transport, &account, &keys.id()),
                )),
                sign: Some((keys.sign.public().clone(), prove_sign(&keys, &account))),
                box_key: Some(keys.box_key.public().clone()),
            },
            Action::Update {
                device: keys.id(),
                change: Change::default(),
                transport: None,
                sign: None,
                box_key: None,
            },
            Action::Servers(vec![Server {
                host: "example.org:443".into(),
                relay: Some("https://relay.example.org/?token=abc".into()),
                key: Some(TransportId([1; 32])),
            }]),
            Action::Servers(Vec::new()),
            Action::Key {
                generation: 1,
                check: [2; 32],
                wrapped: vec![(BoxId([1; 32]), vec![1, 2])],
                previous: Some(vec![3]),
            },
            Action::Recovery(recovery.clone()),
            Action::Recover {
                recovery,
                device: device.clone(),
                time: 5,
            },
            Action::Refuse(hash),
            Action::Name("Ana".into()),
            Action::Unknown {
                kind: 200,
                payload: vec![1, 2, 3],
            },
        ];
        for action in actions {
            let parents = if matches!(action, Action::Genesis { .. }) {
                Vec::new()
            } else {
                vec![hash, OpHash([3; 32])]
            };
            let made = Signed::new(&Signer::Device(&keys), parents, action.clone()).unwrap();
            let read = Signed::read(&made.bytes).unwrap();
            let key = AuthorKey::Device(keys.sign.public());
            read.check(&key).unwrap();
            assert_eq!(
                (read.hash, read.action, read.author, read.parents),
                (made.hash, action, made.author, made.parents)
            );
            let length = made.bytes.len();
            for at in (0..length.min(200))
                .chain((200..length).step_by(271))
                .chain([length - 1])
            {
                let mut changed = made.bytes.clone();
                changed[at] ^= 1;
                assert!(
                    Signed::read(&changed).is_err()
                        || Signed::read(&changed).unwrap().check(&key).is_err(),
                    "byte {at}"
                );
                assert!(Signed::read(&made.bytes[..at]).is_err());
            }
        }
    }

    #[test]
    fn who_has_signed() {
        let (keys, other, recovery) = (
            DeviceKeys::generate(),
            DeviceKeys::generate(),
            RecoveryKey::generate(),
        );
        let parents = || vec![OpHash([1; 32])];
        let by_device = Signed::new(
            &Signer::Device(&keys),
            parents(),
            Action::Name("Ana".into()),
        )
        .unwrap();
        let by_recovery = Signed::new(
            &Signer::Recovery(&recovery),
            parents(),
            Action::Name("Ana".into()),
        )
        .unwrap();
        let public = recovery.public();
        assert_eq!(
            by_device.check(&AuthorKey::Device(other.sign.public())),
            Err(Error::Signature)
        );
        assert_eq!(
            by_device.check(&AuthorKey::Recovery(&public.sign)),
            Err(Error::Signature)
        );
        assert_eq!(
            by_recovery.check(&AuthorKey::Device(keys.sign.public())),
            Err(Error::Signature)
        );
        let read = Signed::read(&by_recovery.bytes).unwrap();
        assert_eq!(read.check(&AuthorKey::Recovery(&public.sign)), Ok(()));
        assert_eq!(
            read.check(&AuthorKey::Recovery(&RecoveryKey::generate().public().sign)),
            Err(Error::Signature)
        );
        // A device can't have a signature of 30 KB, whatever it says.
        let mut claimed = by_recovery.bytes.clone();
        claimed[3 + 32] = 0;
        assert_eq!(Signed::read(&claimed).err(), Some(Error::Signature));
    }

    #[test]
    fn nothing_strange_is_signed() {
        let keys = DeviceKeys::generate();
        let make =
            |action| Signed::new(&Signer::Device(&keys), vec![OpHash([1; 32])], action).err();
        assert_eq!(make(Action::Name("a\u{202e}b".into())), Some(Error::Name));
        assert_eq!(make(Action::Name(String::new())), Some(Error::Name));
        for (host, relay) in [
            ("", None),
            ("a b", None),
            ("ok", Some("http://a")),
            ("ok", Some("http://127.0.0.1:78401")),
            ("ok", Some("http://127.0.0.1:7840@a")),
            ("ok", Some("https://a\"b")),
            ("ok", Some("https://")),
        ] {
            let server = Server {
                host: host.into(),
                relay: relay.map(str::to_owned),
                key: None,
            };
            assert!(
                make(Action::Servers(vec![server])).is_some(),
                "{host} {relay:?}"
            );
        }
        let two = vec![(BoxId([2; 32]), Vec::new()), (BoxId([1; 32]), Vec::new())];
        assert!(
            make(Action::Key {
                generation: 1,
                check: [0; 32],
                wrapped: two,
                previous: None
            })
            .is_some()
        );
        assert!(
            Certificate::new(&keys, &info(" \n"), &AccountId([0; 32]), &OpHash([0; 32])).is_err()
        );
    }

    #[test]
    fn certificates_need_both_keys() {
        let (keys, other) = (DeviceKeys::generate(), DeviceKeys::generate());
        let (account, era) = (AccountId([9; 32]), OpHash([7; 32]));
        let certificate = Certificate::new(&keys, &info("One"), &account, &era).unwrap();
        assert!(certificate.is_first());
        let text = serde_json::to_string(&certificate).unwrap();
        assert_eq!(
            serde_json::from_str::<Certificate>(&text).unwrap(),
            certificate
        );

        let mut stolen = certificate.clone();
        stolen.device.transport = other.transport.id();
        assert_eq!(stolen.check(), Err(Error::Signature));
        let text = serde_json::to_string(&stolen).unwrap();
        assert!(serde_json::from_str::<Certificate>(&text).is_err());
        let mut elsewhere = certificate.clone();
        elsewhere.account = AccountId([8; 32]);
        assert_eq!(elsewhere.check(), Err(Error::Signature));
        for aim in [
            Aim::New,
            Aim::Help,
            Aim::Era(OpHash([8; 32])),
            Aim::After(era),
        ] {
            let mut elsewhere = certificate.clone();
            elsewhere.aim = aim;
            assert_eq!(elsewhere.check(), Err(Error::Signature));
        }
        let mut claimed = certificate;
        claimed.device.id = other.id();
        assert_eq!(claimed.check(), Err(Error::Signature));
        // With other keys, the ID has to be looked up.
        assert!(
            !Certificate::new(&keys.renewed(), &info("One"), &account, &era)
                .unwrap()
                .is_first()
        );
    }
}
