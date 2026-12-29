//! Two devices that don't know each other yet, or two people. See “Pairing” in `CONNECTED.md`.
//!
//! First, both make sure that nobody is in between, in one of three ways:
//!
//! - **Text**, also as a QR code: whoever has read it knows its secret, and proves that. So does whoever shows it.
//! - **Code**: SPAKE2 with it, and a proof from both. Whoever has typed it goes first, so a wrong one is noticed by the side that counts.
//! - **Near**: both show the same digits. Whoever begins settles on a number before it knows that of the other.
//!
//! All proofs and digits are about both devices, their connection and what this is for, so none is of use anywhere else. Then both say who they
//! are, someone agrees on each side, and what is needed is exchanged. Keys of the other side only ever come from the connection.

use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde::{Deserialize, Serialize};
use spake2::{Ed25519Group, Identity, Password, Spake2};
use zeroize::Zeroizing;

use crate::account::{Aim, Certificate, Info, Log, Packed, Sync, is_relay};
use crate::channel::Peer;
use crate::keys::{self, DeviceKeys, whole_word, word};
use crate::recover::six_digits;
use crate::wire::{Reader, Writer};
use crate::{
    AccountId, DeviceId, Error, OpHash, Result, TransportId, base32, base64ed, from_base32,
    plain_name, random,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Purpose {
    /// One's own.
    Device,
    Person,
}

impl Purpose {
    fn number(self) -> u8 {
        match self {
            Purpose::Device => 1,
            Purpose::Person => 2,
        }
    }

    fn of(number: u8) -> Option<Purpose> {
        [Purpose::Device, Purpose::Person]
            .into_iter()
            .find(|purpose| purpose.number() == number)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Way {
    Text,
    Code,
    Near,
}

/// How long an invitation can be used, in milliseconds.
const OPEN: u64 = 5 * 60 * 1000;
/// How long someone can take to agree.
const PATIENCE: u64 = 5 * 60 * 1000;
/// Wrong guesses until a code is void.
const TRIES: u32 = 3;
const NUMBERS: u32 = 1_000_000;

// Where to go.

/// What someone needs to reach a device. Only a hint: who is there shows in the handshake.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Meeting {
    pub key: TransportId,
    pub device: DeviceId,
    pub relay: Option<String>,
    pub addresses: Vec<SocketAddr>,
}

const MOST_ADDRESSES: usize = 8;
const MEETING: &str = "byo-meet1:";
const TEXT: &str = "byo1:";

impl Meeting {
    pub(crate) fn write(&self, to: &mut Writer) {
        to.raw(&self.key.0);
        to.raw(&self.device.0);
        to.maybe(
            self.relay.as_deref().filter(|relay| is_relay(relay)),
            |to, relay| to.bytes(relay.as_bytes()),
        );
        let addresses = &self.addresses[..self.addresses.len().min(MOST_ADDRESSES)];
        to.u8(addresses.len() as u8);
        for address in addresses {
            match address.ip() {
                IpAddr::V4(ip) => {
                    to.u8(4);
                    to.raw(&ip.octets());
                }
                IpAddr::V6(ip) => {
                    to.u8(6);
                    to.raw(&ip.octets());
                }
            }
            to.u16(address.port());
        }
    }

    pub(crate) fn read(from: &mut Reader) -> Result<Meeting> {
        let (key, device) = (TransportId(from.array()?), DeviceId(from.array()?));
        let relay = from.maybe(|from| from.text(512))?;
        if !relay.as_deref().is_none_or(is_relay) {
            return Err(from.wrong());
        }
        let count = usize::from(from.u8()?);
        if count > MOST_ADDRESSES {
            return Err(from.wrong());
        }
        let mut addresses = Vec::new();
        for _ in 0..count {
            let ip: IpAddr = match from.u8()? {
                4 => from.array::<4>()?.into(),
                6 => from.array::<16>()?.into(),
                _ => return Err(from.wrong()),
            };
            addresses.push(SocketAddr::new(ip, from.u16()?));
        }
        Ok(Meeting {
            key,
            device,
            relay,
            addresses,
        })
    }

    /// For mailboxes of codes.
    pub fn to_text(&self) -> String {
        let mut to = Writer::default();
        self.write(&mut to);
        format!("{MEETING}{}", with_check(&to.0))
    }

    pub fn parse(text: &str) -> Result<Meeting> {
        let bytes = without(MEETING, text).ok_or(Error::NotAnInvitation)?;
        let mut from = Reader::new(&bytes, "where a device is");
        let meeting = Meeting::read(&mut from)?;
        from.end()?;
        Ok(meeting)
    }
}

/// Notices if something was typed wrong or is missing.
fn sum(bytes: &[u8]) -> [u8; 4] {
    *blake3::Hasher::new_derive_key("byo-link checksum of a text v1")
        .update(bytes)
        .finalize()
        .as_bytes()
        .first_chunk()
        .expect("32 are more than 4")
}

pub(crate) fn with_check(bytes: &[u8]) -> String {
    base32(&[bytes, &sum(bytes)].concat())
}

/// The bytes of a text that begins with this, also with capitals.
pub(crate) fn without(front: &str, text: &str) -> Option<Zeroizing<Vec<u8>>> {
    let text = text.trim();
    if text.len() > 4096 || !text.get(..front.len())?.eq_ignore_ascii_case(front) {
        return None;
    }
    let mut bytes = Zeroizing::new(from_base32(&text[front.len()..])?);
    let end = bytes.len().checked_sub(4)?;
    if bytes[end..] != sum(&bytes[..end]) {
        return None;
    }
    bytes.truncate(end);
    Some(bytes)
}

// What is shown.

struct Inside {
    purpose: Purpose,
    secret: Secret,
    made: u64,
    wrong: u32,
    is_used: bool,
    is_cancelled: bool,
}

#[derive(Clone)]
enum Secret {
    Text {
        meeting: Meeting,
        secret: Zeroizing<[u8; 16]>,
    },
    Code(Code),
}

/// The number is only for finding each other. The words are what nobody else knows, about 4 million ways.
#[derive(Clone)]
struct Code {
    number: u32,
    words: Zeroizing<String>,
}

impl Code {
    fn text(&self) -> String {
        format!("{}-{}", self.number, *self.words)
    }
}

/// Clones are the same invitation: it works once, however many connections try it.
#[derive(Clone)]
pub struct Invitation(Arc<Mutex<Inside>>);

impl std::fmt::Debug for Invitation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Invitation({:?}, {:?})", self.purpose(), self.way())
    }
}

impl Invitation {
    fn new(purpose: Purpose, secret: Secret, now: u64) -> Invitation {
        Invitation(Arc::new(Mutex::new(Inside {
            purpose,
            secret,
            made: now,
            wrong: 0,
            is_used: false,
            is_cancelled: false,
        })))
    }

    pub fn text(purpose: Purpose, meeting: Meeting, now: u64) -> Result<Invitation> {
        if meeting.addresses.len() > MOST_ADDRESSES
            || !meeting.relay.as_deref().is_none_or(is_relay)
        {
            return Err(Error::Malformed("where this device is"));
        }
        Ok(Self::new(
            purpose,
            Secret::Text {
                meeting,
                secret: Zeroizing::new(random()),
            },
            now,
        ))
    }

    pub fn code(purpose: Purpose, number: u32, now: u64) -> Result<Invitation> {
        if number >= NUMBERS {
            return Err(Error::Malformed("the number of a code"));
        }
        let [one, two, three, four] = random();
        let words = Zeroizing::new(format!(
            "{}-{}",
            word(u16::from_be_bytes([one, two])),
            word(u16::from_be_bytes([three, four]))
        ));
        Ok(Self::new(
            purpose,
            Secret::Code(Code { number, words }),
            now,
        ))
    }

    fn inside(&self) -> MutexGuard<'_, Inside> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn shown(&self) -> String {
        let inside = self.inside();
        match &inside.secret {
            Secret::Text { meeting, secret } => {
                let mut to = Writer::default();
                to.u8(inside.purpose.number());
                to.raw(&secret[..]);
                meeting.write(&mut to);
                format!("{TEXT}{}", with_check(&to.0))
            }
            Secret::Code(code) => code.text(),
        }
    }

    /// The same in capitals, of which more fit into a QR code.
    pub fn qr(&self) -> String {
        self.shown().to_uppercase()
    }

    pub fn purpose(&self) -> Purpose {
        self.inside().purpose
    }

    pub fn way(&self) -> Way {
        match self.inside().secret {
            Secret::Text { .. } => Way::Text,
            Secret::Code(_) => Way::Code,
        }
    }

    /// In milliseconds, of the clock that `now` is of.
    pub fn until(&self) -> u64 {
        self.inside().made.saturating_add(OPEN)
    }

    pub fn is_open(&self, now: u64) -> bool {
        self.inside().check(now).is_ok()
    }

    pub fn cancel(&self) {
        self.inside().is_cancelled = true;
    }
}

impl Inside {
    fn check(&self, now: u64) -> Result<()> {
        if self.is_used {
            Err(Error::Used)
        } else if self.wrong >= TRIES {
            Err(Error::TooManyTries)
        } else if self.is_cancelled {
            Err(Error::Cancelled)
        } else if now < self.made || now - self.made >= OPEN {
            Err(Error::Expired)
        } else {
            Ok(())
        }
    }

    /// Uses it up if the other side has proven that it knows it. Two that try at the same time can't both.
    fn use_up(&mut self, is_right: bool, now: u64) -> Result<()> {
        self.check(now)?;
        if is_right {
            self.is_used = true;
            return Ok(());
        }
        self.wrong += 1;
        Err(if self.wrong >= TRIES {
            Error::TooManyTries
        } else {
            Error::WrongCode
        })
    }
}

// What was read or typed.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    Scanned,
    Typed,
    /// Anybody can send one, so it never adds a device.
    Link,
}

#[derive(Clone)]
pub struct TextTicket {
    purpose: Purpose,
    meeting: Meeting,
    secret: Zeroizing<[u8; 16]>,
    origin: Origin,
}

#[derive(Clone)]
pub struct CodeTicket {
    purpose: Purpose,
    code: Code,
}

#[derive(Clone)]
pub enum Ticket {
    Text(TextTicket),
    Code(CodeTicket),
}

impl std::fmt::Debug for Ticket {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(if matches!(self, Ticket::Text(_)) {
            "Ticket::Text(…)"
        } else {
            "Ticket::Code(…)"
        })
    }
}

fn read_text(text: &str) -> Result<(Purpose, Zeroizing<[u8; 16]>, Meeting)> {
    let bytes = without(TEXT, text).ok_or(Error::NotAnInvitation)?;
    let mut from = Reader::new(&bytes, "an invitation");
    let purpose = Purpose::of(from.u8()?).ok_or(Error::Newer)?;
    let secret = Zeroizing::new(from.array()?);
    let meeting = Meeting::read(&mut from)?;
    from.end()?;
    Ok((purpose, secret, meeting))
}

/// What a `byo1:` text is for, to open the right window.
pub fn purpose_of(text: &str) -> Option<Purpose> {
    read_text(text).ok().map(|(purpose, _, _)| purpose)
}

impl Ticket {
    /// `purpose` is that of the window where it was read or typed.
    pub fn parse(text: &str, purpose: Purpose, origin: Origin) -> Result<Ticket> {
        if origin == Origin::Link && purpose == Purpose::Device {
            return Err(Error::Link);
        }
        let text = text.trim();
        if text
            .get(..TEXT.len())
            .is_some_and(|front| front.eq_ignore_ascii_case(TEXT))
        {
            let (found, secret, meeting) = read_text(text)?;
            if found != purpose {
                return Err(Error::WrongPurpose);
            }
            return Ok(Ticket::Text(TextTicket {
                purpose,
                meeting,
                secret,
                origin,
            }));
        }
        if text.len() > 64 {
            return Err(Error::NotAnInvitation);
        }
        let mut parts = text
            .split(|one: char| !one.is_alphanumeric())
            .filter(|part| !part.is_empty());
        let (Some(number), Some(one), Some(two), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return Err(Error::NotAnInvitation);
        };
        let number = number
            .parse::<u32>()
            .ok()
            .filter(|number| *number < NUMBERS)
            .ok_or(Error::NotAnInvitation)?;
        let (one, two) = (
            whole_word(one).ok_or(Error::UnknownWord(1))?,
            whole_word(two).ok_or(Error::UnknownWord(2))?,
        );
        Ok(Ticket::Code(CodeTicket {
            purpose,
            code: Code {
                number,
                words: Zeroizing::new(format!("{one}-{two}")),
            },
        }))
    }

    /// Of a text: whom to connect to.
    pub fn meeting(&self) -> Option<&Meeting> {
        match self {
            Ticket::Text(ticket) => Some(&ticket.meeting),
            Ticket::Code(_) => None,
        }
    }

    /// Of a code: which mailbox has a `Meeting`.
    pub fn number(&self) -> Option<u32> {
        match self {
            Ticket::Text(_) => None,
            Ticket::Code(ticket) => Some(ticket.code.number),
        }
    }

    pub fn purpose(&self) -> Purpose {
        match self {
            Ticket::Text(ticket) => ticket.purpose,
            Ticket::Code(ticket) => ticket.purpose,
        }
    }
}

// What both say.

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
enum Frame {
    /// The first one, by whoever has read a text.
    Text {
        purpose: Purpose,
        /// It came with a link, so nobody can be sure whom it is from.
        link: bool,
        #[serde(with = "base64ed")]
        proof: Vec<u8>,
    },
    TextToo {
        #[serde(with = "base64ed")]
        proof: Vec<u8>,
    },
    /// The first one, by whoever has typed a code.
    Code {
        purpose: Purpose,
        #[serde(with = "base64ed")]
        share: Vec<u8>,
    },
    CodeToo {
        #[serde(with = "base64ed")]
        share: Vec<u8>,
    },
    Know {
        #[serde(with = "base64ed")]
        proof: Vec<u8>,
    },
    KnowToo {
        #[serde(with = "base64ed")]
        proof: Vec<u8>,
    },
    /// The first one in a local network.
    Near {
        purpose: Purpose,
        #[serde(with = "base64ed")]
        commitment: Vec<u8>,
    },
    NearToo {
        #[serde(with = "base64ed")]
        number: Vec<u8>,
    },
    Open {
        #[serde(with = "base64ed")]
        number: Vec<u8>,
    },

    /// Who that is. `member` if it is in an account.
    Hello {
        info: Info,
        member: Option<Member>,
    },
    /// Neither had an account, and whoever has shown the code has made one now.
    Founded {
        member: Member,
    },
    /// Someone has agreed. A new device adds what it signs for that.
    Agree {
        certificate: Option<Certificate>,
    },
    /// A part of the log, seen from this era.
    Log {
        era: OpHash,
        operations: Vec<Packed>,
        more: bool,
    },
    Done,
    Cancel {
        why: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Member {
    account: AccountId,
    era: OpHash,
    name: String,
}

static REASONS: [(&str, Error); 9] = [
    ("wrong-code", Error::WrongCode),
    ("void", Error::TooManyTries),
    ("expired", Error::Expired),
    ("used", Error::Used),
    ("wrong-purpose", Error::WrongPurpose),
    ("both", Error::BothInAccount),
    ("neither", Error::NeitherInAccount),
    ("self", Error::Self_),
    ("timeout", Error::TimedOut),
];

fn reason(error: &Error) -> &'static str {
    REASONS
        .iter()
        .find(|(_, known)| known == error)
        .map_or("cancelled", |(name, _)| *name)
}

/// All of a log that is sent while pairing.
const LARGEST_LOG: usize = 64 << 20;

/// Who we are.
#[derive(Clone, Copy)]
pub enum Me<'a> {
    /// For people, and the device that adds another one.
    Member { log: &'a Log, keys: &'a DeviceKeys },
    New {
        keys: &'a DeviceKeys,
        info: &'a Info,
    },
}

#[derive(Debug)]
pub enum Output {
    /// JSON, for one frame.
    Send(Vec<u8>),
    /// Someone has to agree: then call `confirm`, or else `cancel`.
    Ask(Question),
    /// Neither of these devices has an account. If `joins` is true, this one has shown the code: someone enters a name here, and once there is an
    /// account, call `founded`. The other one waits for that. `Ask` comes after it on both.
    Neither(Question),
    /// Add this device to the account, and then call `added`.
    Add(Certificate),
    Done(Outcome),
    /// It is over.
    Failed(Error),
}

/// Names are what the other side says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    pub purpose: Purpose,
    /// Both have to see the same ones.
    pub digits: Option<String>,
    /// Of the device that comes, the account that we go into, or the person.
    pub name: String,
    pub kind: String,
    pub system: String,
    /// It comes into our account, or into the one that we can make now.
    pub joins: bool,
}

#[derive(Debug)]
pub enum Outcome {
    /// To our account.
    Added(DeviceId),
    /// This device is in the account now.
    SignedIn(Log),
    Person(Met),
}

#[derive(Clone, Debug)]
pub struct Met {
    pub account: AccountId,
    pub log: Log,
    pub device: DeviceId,
    pub name: String,
    /// It is certainly them. Not after a link, which anyone can send.
    pub verified: bool,
}

/// How far the first part is.
enum Proof {
    /// Waits for `Text`.
    Text {
        invitation: Invitation,
        secret: Zeroizing<[u8; 16]>,
    },
    TextSent {
        secret: Zeroizing<[u8; 16]>,
    },
    /// Waits for `Code`.
    Code {
        invitation: Invitation,
        code: Code,
    },
    CodeSent {
        spake: Spake2<Ed25519Group>,
    },
    CodeAnswered {
        invitation: Invitation,
        key: Zeroizing<Vec<u8>>,
    },
    KnowSent {
        key: Zeroizing<Vec<u8>>,
    },
    /// Waits for `Near`.
    Near,
    NearSent {
        number: [u8; 32],
    },
    NearAnswered {
        number: [u8; 32],
        commitment: [u8; 32],
    },
    Done,
    /// While something is done, or after it went wrong.
    Broken,
}

struct Own {
    device: DeviceId,
    transport: TransportId,
    info: Info,
    member: Option<Member>,
    /// Of a device without an account, to sign that it wants to come into one.
    keys: Option<DeviceKeys>,
    /// Of a person, or once a device was added.
    log: Option<Log>,
}

pub struct Pairing {
    purpose: Purpose,
    peer: Peer,
    own: Own,
    /// Whether we have connected to them. Both see it the same way.
    is_first: bool,
    proof: Proof,
    digits: Option<String>,
    is_verified: bool,
    /// What they have said.
    hello: Option<(Info, Option<Member>)>,
    is_agreed: bool,
    is_agreed_there: bool,
    certificate: Option<Certificate>,
    is_adding: bool,
    /// What we have to say is said.
    is_sent: bool,
    operations: Vec<Vec<u8>>,
    size: usize,
    received: Option<Log>,
    is_done_there: bool,
    last: u64,
    is_over: bool,
}

impl std::fmt::Debug for Pairing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Pairing({:?} with {})", self.purpose, self.peer.device)
    }
}

impl Pairing {
    fn new(
        purpose: Purpose,
        me: Me,
        peer: &Peer,
        is_first: bool,
        proof: Proof,
        now: u64,
    ) -> Result<Pairing> {
        let own = match me {
            Me::Member { log, keys } => {
                let device = log
                    .state()
                    .devices
                    .get(&keys.id())
                    .filter(|_| log.is_member(keys))
                    .ok_or(Error::NotMember)?;
                if purpose == Purpose::Device && device.shared {
                    return Err(Error::NotAllowed(
                        "a shared device can’t change the account",
                    ));
                }
                let state = log.state();
                Own {
                    device: device.id,
                    transport: keys.transport.id(),
                    info: Info {
                        name: device.name.clone(),
                        kind: device.kind.clone(),
                        system: device.system.clone(),
                    },
                    member: Some(Member {
                        account: log.account(),
                        era: state.era,
                        name: state.name.clone(),
                    }),
                    keys: None,
                    log: (purpose == Purpose::Person).then(|| log.clone()),
                }
            }
            // Someone without an account has nothing to give to others.
            Me::New { .. } if purpose == Purpose::Person => return Err(Error::NotMember),
            Me::New { keys, info } => Own {
                device: keys.id(),
                transport: keys.transport.id(),
                info: info.clone(),
                member: None,
                keys: Some(keys.clone()),
                log: None,
            },
        };
        if own.device == peer.device || own.transport == peer.transport {
            return Err(Error::Self_);
        }
        Ok(Pairing {
            purpose,
            peer: peer.clone(),
            own,
            is_first,
            proof,
            digits: None,
            is_verified: true,
            hello: None,
            is_agreed: false,
            is_agreed_there: false,
            certificate: None,
            is_adding: false,
            is_sent: false,
            operations: Vec::new(),
            size: 0,
            received: None,
            is_done_there: false,
            last: now,
            is_over: false,
        })
    }

    /// Someone has connected to the device that shows an invitation.
    pub fn shown(invitation: &Invitation, me: Me, peer: &Peer, now: u64) -> Result<Pairing> {
        let (purpose, secret) = {
            let inside = invitation.inside();
            inside.check(now)?;
            (inside.purpose, inside.secret.clone())
        };
        let invitation = invitation.clone();
        let proof = match secret {
            Secret::Text { secret, .. } => Proof::Text { invitation, secret },
            Secret::Code(code) => Proof::Code { invitation, code },
        };
        Self::new(purpose, me, peer, false, proof, now)
    }

    /// We have connected to the device of a ticket.
    pub fn join(ticket: &Ticket, me: Me, peer: &Peer, now: u64) -> Result<(Pairing, Vec<Output>)> {
        let mut pairing = Self::new(ticket.purpose(), me, peer, true, Proof::Broken, now)?;
        let purpose = pairing.purpose;
        let frame = match ticket {
            Ticket::Text(ticket) => {
                if ticket.meeting.key != peer.transport || ticket.meeting.device != peer.device {
                    return Err(Error::WrongPeer);
                }
                let link = ticket.origin == Origin::Link;
                pairing.is_verified = !link;
                let proof = pairing
                    .prove("text", &ticket.secret[..], true)
                    .as_bytes()
                    .to_vec();
                pairing.proof = Proof::TextSent {
                    secret: ticket.secret.clone(),
                };
                Frame::Text {
                    purpose,
                    link,
                    proof,
                }
            }
            Ticket::Code(ticket) => {
                let (shown, typed) = pairing.identities();
                let (spake, share) = Spake2::<Ed25519Group>::start_b(
                    &Password::new(ticket.code.text()),
                    &shown,
                    &typed,
                );
                pairing.proof = Proof::CodeSent { spake };
                Frame::Code { purpose, share }
            }
        };
        let outputs = vec![send(&frame)?];
        Ok((pairing, outputs))
    }

    /// We begin with a device in the same network.
    pub fn near(purpose: Purpose, me: Me, peer: &Peer, now: u64) -> Result<(Pairing, Vec<Output>)> {
        let number = random();
        let pairing = Self::new(purpose, me, peer, true, Proof::NearSent { number }, now)?;
        let outputs = vec![send(&Frame::Near {
            purpose,
            commitment: pairing.commitment(&number).to_vec(),
        })?];
        Ok((pairing, outputs))
    }

    /// Someone in the same network has begun.
    pub fn near_answer(purpose: Purpose, me: Me, peer: &Peer, now: u64) -> Result<Pairing> {
        Self::new(purpose, me, peer, false, Proof::Near, now)
    }

    pub fn purpose(&self) -> Purpose {
        self.purpose
    }

    pub fn peer(&self) -> &Peer {
        &self.peer
    }

    pub fn is_over(&self) -> bool {
        self.is_over
    }

    // The first part: nobody is in between.

    /// What both sides know by themselves, the same on both.
    fn about(&self) -> Vec<u8> {
        let ours = (&self.own.device, &self.own.transport);
        let theirs = (&self.peer.device, &self.peer.transport);
        let (first, second) = if self.is_first {
            (ours, theirs)
        } else {
            (theirs, ours)
        };
        let mut about = Writer::default();
        about.u8(self.purpose.number());
        for (device, transport) in [first, second] {
            about.raw(&device.0);
            about.raw(&transport.0);
        }
        about.0
    }

    /// Whoever shows a code, and whoever has typed it.
    fn identities(&self) -> (Identity, Identity) {
        let about = self.about();
        (
            Identity::new(&[b"shown", &about[..]].concat()),
            Identity::new(&[b"typed", &about[..]].concat()),
        )
    }

    /// `by_first`: of whoever has connected.
    fn prove(&self, way: &str, secret: &[u8], by_first: bool) -> blake3::Hash {
        let key = Zeroizing::new(blake3::derive_key(
            "byo-link proof while pairing v1",
            secret,
        ));
        let mut said = Writer::default();
        said.bytes(way.as_bytes());
        said.flag(by_first);
        said.raw(&self.about());
        blake3::keyed_hash(&key, &said.0)
    }

    fn commitment(&self, number: &[u8; 32]) -> [u8; 32] {
        let mut hasher = blake3::Hasher::new_derive_key("byo-link pairing commitment v1");
        *hasher
            .update(number)
            .update(&self.about())
            .finalize()
            .as_bytes()
    }

    fn digits(&self, first: &[u8; 32], second: &[u8; 32]) -> String {
        let mut hasher = blake3::Hasher::new_derive_key("byo-link pairing digits v1");
        six_digits(
            &hasher
                .update(first)
                .update(second)
                .update(&self.about())
                .finalize(),
        )
    }

    /// The other one says what it is for. Both windows have to be the same.
    fn same(&self, purpose: Purpose) -> Result<()> {
        if purpose == self.purpose {
            Ok(())
        } else {
            Err(Error::WrongPurpose)
        }
    }

    fn proof(&mut self, frame: Frame, now: u64) -> Result<Vec<Output>> {
        // Whatever isn't expected ends it.
        let proof = std::mem::replace(&mut self.proof, Proof::Broken);
        let mut outputs = Vec::new();
        self.proof = match (proof, frame) {
            (
                Proof::Text { invitation, secret },
                Frame::Text {
                    purpose,
                    link,
                    proof,
                },
            ) => {
                self.same(purpose)?;
                if link && purpose == Purpose::Device {
                    return Err(Error::Link);
                }
                let is_right = is_hash(&self.prove("text", &secret[..], true), &proof);
                // Nobody can guess 16 bytes, so a wrong one doesn't count.
                if !is_right {
                    return Err(Error::WrongCode);
                }
                invitation.inside().use_up(true, now)?;
                self.is_verified = !link;
                outputs.push(send(&Frame::TextToo {
                    proof: self.prove("text", &secret[..], false).as_bytes().to_vec(),
                })?);
                Proof::Done
            }
            (Proof::TextSent { secret }, Frame::TextToo { proof }) => {
                if !is_hash(&self.prove("text", &secret[..], false), &proof) {
                    return Err(Error::WrongPeer);
                }
                Proof::Done
            }
            (Proof::Code { invitation, code }, Frame::Code { purpose, share }) => {
                self.same(purpose)?;
                invitation.inside().check(now)?;
                let (shown, typed) = self.identities();
                let (spake, own) =
                    Spake2::<Ed25519Group>::start_a(&Password::new(code.text()), &shown, &typed);
                let key = Zeroizing::new(spake.finish(&share).map_err(|_| Error::Unexpected)?);
                outputs.push(send(&Frame::CodeToo { share: own })?);
                Proof::CodeAnswered { invitation, key }
            }
            (Proof::CodeSent { spake }, Frame::CodeToo { share }) => {
                let key = Zeroizing::new(spake.finish(&share).map_err(|_| Error::Unexpected)?);
                outputs.push(send(&Frame::Know {
                    proof: self.prove("code", &key, true).as_bytes().to_vec(),
                })?);
                Proof::KnowSent { key }
            }
            (Proof::CodeAnswered { invitation, key }, Frame::Know { proof }) => {
                let is_right = is_hash(&self.prove("code", &key, true), &proof);
                invitation.inside().use_up(is_right, now)?;
                outputs.push(send(&Frame::KnowToo {
                    proof: self.prove("code", &key, false).as_bytes().to_vec(),
                })?);
                Proof::Done
            }
            (Proof::KnowSent { key }, Frame::KnowToo { proof }) => {
                if !is_hash(&self.prove("code", &key, false), &proof) {
                    return Err(Error::WrongCode);
                }
                Proof::Done
            }
            (
                Proof::Near,
                Frame::Near {
                    purpose,
                    commitment,
                },
            ) => {
                self.same(purpose)?;
                let commitment = commitment.try_into().map_err(|_| Error::Unexpected)?;
                let number: [u8; 32] = random();
                outputs.push(send(&Frame::NearToo {
                    number: number.to_vec(),
                })?);
                Proof::NearAnswered { number, commitment }
            }
            (Proof::NearSent { number }, Frame::NearToo { number: theirs }) => {
                let theirs = theirs.try_into().map_err(|_| Error::Unexpected)?;
                self.digits = Some(self.digits(&number, &theirs));
                outputs.push(send(&Frame::Open {
                    number: number.to_vec(),
                })?);
                Proof::Done
            }
            (Proof::NearAnswered { number, commitment }, Frame::Open { number: theirs }) => {
                let theirs = theirs.try_into().map_err(|_| Error::Unexpected)?;
                if self.commitment(&theirs) != commitment {
                    return Err(Error::WrongPeer);
                }
                self.digits = Some(self.digits(&theirs, &number));
                Proof::Done
            }
            _ => return Err(Error::Unexpected),
        };
        if matches!(self.proof, Proof::Done) {
            outputs.push(send(&Frame::Hello {
                info: self.own.info.clone(),
                member: self.own.member.clone(),
            })?);
        }
        Ok(outputs)
    }

    // The second part: who that is, and what is exchanged.

    fn hello(&mut self, info: &Info, member: Option<Member>) -> Result<Vec<Output>> {
        if self.hello.is_some() {
            return Err(Error::Unexpected);
        }
        let member = member.map(|member| Member {
            name: plain_name(&member.name),
            ..member
        });
        match (self.purpose, &self.own.member, &member) {
            (Purpose::Device, Some(_), Some(_)) => return Err(Error::BothInAccount),
            (Purpose::Device, ..) => {}
            (Purpose::Person, Some(ours), Some(theirs)) if ours.account == theirs.account => {
                return Err(Error::Self_);
            }
            (Purpose::Person, Some(_), Some(_)) => {}
            (Purpose::Person, ..) => return Err(Error::Unexpected),
        }
        let info = Info {
            name: plain_name(&info.name),
            kind: info
                .kind
                .chars()
                .filter(|one| one.is_ascii_lowercase())
                .take(16)
                .collect(),
            system: plain_name(&info.system),
        };
        self.hello = Some((info, member));
        let question = self.question()?;
        Ok(vec![if self.is_waiting() {
            Output::Neither(question)
        } else {
            Output::Ask(question)
        }])
    }

    fn question(&self) -> Result<Question> {
        let (info, member) = self.hello.as_ref().ok_or(Error::Unexpected)?;
        Ok(Question {
            purpose: self.purpose,
            digits: self.digits.clone(),
            name: member
                .as_ref()
                .map_or(&info.name, |member| &member.name)
                .clone(),
            kind: info.kind.clone(),
            system: info.system.clone(),
            joins: member.is_none() && !(self.is_waiting() && self.is_first),
        })
    }

    /// Both have said who they are, and neither has an account yet.
    fn is_waiting(&self) -> bool {
        self.purpose == Purpose::Device
            && self.own.member.is_none()
            && matches!(self.hello, Some((_, None)))
    }

    /// The other side has made an account. Only whoever has shown the code can, so that there are never two.
    fn founded_there(&mut self, member: Member) -> Result<Vec<Output>> {
        if !self.is_waiting() || !self.is_first {
            return Err(Error::Unexpected);
        }
        if let Some((_, theirs)) = &mut self.hello {
            *theirs = Some(Member {
                name: plain_name(&member.name),
                ..member
            });
        }
        Ok(vec![Output::Ask(self.question()?)])
    }

    fn found(&mut self, log: &Log) -> Result<Vec<Output>> {
        let keys = self.own.keys.as_ref().ok_or(Error::NotMember)?;
        if !log.is_member(keys) {
            return Err(Error::NotMember);
        }
        let state = log.state();
        let member = Member {
            account: log.account(),
            era: state.era,
            name: state.name.clone(),
        };
        (self.own.member, self.own.keys) = (Some(member.clone()), None);
        Ok(vec![
            send(&Frame::Founded { member })?,
            Output::Ask(self.question()?),
        ])
    }

    /// Does what is possible now.
    fn go_on(&mut self) -> Result<Vec<Output>> {
        let mut outputs = Vec::new();
        if !(self.is_agreed && self.is_agreed_there) || self.is_over {
            return Ok(outputs);
        }
        match (self.purpose, &self.own.member) {
            // It comes into our account.
            (Purpose::Device, Some(_)) => {
                if !self.is_adding {
                    let certificate = self.certificate.clone().ok_or(Error::Unexpected)?;
                    self.is_adding = true;
                    outputs.push(Output::Add(certificate));
                } else if self.is_sent && self.is_done_there {
                    outputs.push(self.finish(Outcome::Added(self.peer.device)));
                }
            }
            // We come into theirs.
            (Purpose::Device, None) => {
                if let Some(log) = self.received.take() {
                    if !log.state().devices.contains_key(&self.own.device) {
                        return Err(Error::NotTheirs);
                    }
                    outputs.push(send(&Frame::Done)?);
                    outputs.push(self.finish(Outcome::SignedIn(log)));
                }
            }
            (Purpose::Person, _) => {
                if !self.is_sent {
                    self.is_sent = true;
                    if let Some(log) = self.own.log.take() {
                        outputs.extend(send_log(&log)?);
                    }
                }
                if self.is_done_there
                    && let Some(log) = self.received.take()
                {
                    let met = Met {
                        account: log.account(),
                        name: log.state().name.clone(),
                        log,
                        device: self.peer.device,
                        verified: self.is_verified,
                    };
                    outputs.push(self.finish(Outcome::Person(met)));
                }
            }
        }
        Ok(outputs)
    }

    fn finish(&mut self, outcome: Outcome) -> Output {
        self.is_over = true;
        Output::Done(outcome)
    }

    fn agree(&mut self, certificate: Option<Certificate>) -> Result<()> {
        if self.is_agreed_there || self.hello.is_none() || self.is_waiting() {
            return Err(Error::Unexpected);
        }
        let expects_one = self.purpose == Purpose::Device && self.own.member.is_some();
        match (&certificate, &self.own.member) {
            (None, _) if !expects_one => {}
            (Some(certificate), Some(own)) if expects_one => {
                // It was read, so its signatures are right. But it has to be of the device at the other end, and for us.
                let device = certificate.device();
                let is_theirs = device.id == self.peer.device
                    && device.sign == self.peer.sign
                    && device.transport == self.peer.transport;
                if !is_theirs {
                    return Err(Error::WrongPeer);
                }
                if *certificate.account() != own.account || certificate.aim() != Aim::Era(own.era) {
                    return Err(Error::WrongAccount);
                }
            }
            _ => return Err(Error::Unexpected),
        }
        self.certificate = certificate;
        self.is_agreed_there = true;
        Ok(())
    }

    fn log(&mut self, era: &OpHash, operations: Vec<Packed>, more: bool) -> Result<()> {
        let expects_one = self.purpose == Purpose::Person || self.own.member.is_none();
        let said = self.hello.as_ref().and_then(|(_, member)| member.clone());
        let said = said
            .filter(|_| {
                expects_one && self.is_agreed && self.is_agreed_there && self.received.is_none()
            })
            .ok_or(Error::Unexpected)?;
        for operation in operations {
            self.size += operation.0.len();
            self.operations.push(operation.0);
        }
        if self.size > LARGEST_LOG || self.operations.len() > 32 << 10 {
            return Err(Error::TooLarge);
        }
        if more {
            return Ok(());
        }
        let log = Log::assemble(&said.account, era, &std::mem::take(&mut self.operations))?;
        if log.state().by_peer(&self.peer).is_none() {
            return Err(Error::NotTheirs);
        }
        self.received = Some(log);
        Ok(())
    }

    fn frame(&mut self, frame: &[u8], now: u64) -> Result<Vec<Output>> {
        if frame.len() > crate::frame::LARGEST {
            return Err(Error::TooLarge);
        }
        let frame: Frame = serde_json::from_slice(frame).map_err(|_| Error::Unexpected)?;
        if let Frame::Cancel { why } = &frame {
            let known = REASONS
                .iter()
                .find(|(name, _)| name == why)
                .map(|(_, error)| error.clone());
            self.is_over = true;
            return Ok(vec![Output::Failed(known.unwrap_or(Error::CancelledThere))]);
        }
        if !matches!(self.proof, Proof::Done) {
            return self.proof(frame, now);
        }
        let mut outputs = Vec::new();
        match frame {
            Frame::Hello { info, member } => return self.hello(&info, member),
            Frame::Founded { member } => return self.founded_there(member),
            Frame::Agree { certificate } => self.agree(certificate)?,
            Frame::Log {
                era,
                operations,
                more,
            } => {
                self.log(&era, operations, more)?;
                if self.received.is_some() && self.purpose == Purpose::Person {
                    outputs.push(send(&Frame::Done)?);
                }
            }
            // Only after they have what we have sent.
            Frame::Done if self.is_sent => self.is_done_there = true,
            _ => return Err(Error::Unexpected),
        }
        outputs.extend(self.go_on()?);
        Ok(outputs)
    }

    fn fail(&mut self, error: Error) -> Vec<Output> {
        self.is_over = true;
        let cancel = send(&Frame::Cancel {
            why: reason(&error).to_owned(),
        });
        cancel.into_iter().chain([Output::Failed(error)]).collect()
    }

    fn done(&mut self, done: Result<Vec<Output>>) -> Vec<Output> {
        done.unwrap_or_else(|error| self.fail(error))
    }

    /// A frame of the stream.
    pub fn message(&mut self, frame: &[u8], now: u64) -> Vec<Output> {
        if self.is_over {
            return Vec::new();
        }
        self.last = now;
        let done = self.frame(frame, now);
        self.done(done)
    }

    /// Someone has agreed to `Output::Ask`. If there were digits, they are the same.
    pub fn confirm(&mut self, now: u64) -> Vec<Output> {
        let is_asked = self.hello.is_some() && !self.is_waiting() && !self.is_agreed;
        if self.is_over || !is_asked {
            return Vec::new();
        }
        self.last = now;
        self.is_agreed = true;
        let done = self.say_agreed();
        self.done(done)
    }

    fn say_agreed(&mut self) -> Result<Vec<Output>> {
        let theirs = self.hello.as_ref().and_then(|(_, member)| member.as_ref());
        let certificate = match (&self.own.keys, theirs) {
            (Some(keys), Some(member)) => Some(Certificate::new(
                keys,
                &self.own.info,
                &member.account,
                &member.era,
            )?),
            _ => None,
        };
        let mut outputs = vec![send(&Frame::Agree { certificate })?];
        outputs.extend(self.go_on()?);
        Ok(outputs)
    }

    /// After `Output::Neither` with `joins`: this device has just made an account, which has this log. From here on, it is as if it had always had it.
    /// Nothing happens on the other side of the connection, which can't do this.
    pub fn founded(&mut self, log: &Log, now: u64) -> Vec<Output> {
        if self.is_over || self.is_first || !self.is_waiting() {
            return Vec::new();
        }
        self.last = now;
        let done = self.found(log);
        self.done(done)
    }

    /// After `Output::Add` was done, with the log that has the new device.
    pub fn added(&mut self, log: &Log, now: u64) -> Vec<Output> {
        if self.is_over || !self.is_adding || self.is_sent {
            return Vec::new();
        }
        self.last = now;
        if log.state().by_peer(&self.peer).is_none() {
            return self.fail(Error::UnknownDevice);
        }
        self.is_sent = true;
        let done = send_log(log);
        self.done(done)
    }

    pub fn cancel(&mut self) -> Vec<Output> {
        if self.is_over {
            Vec::new()
        } else {
            self.fail(Error::Cancelled)
        }
    }

    /// The connection has ended.
    pub fn lost(&mut self) -> Vec<Output> {
        if self.is_over {
            return Vec::new();
        }
        self.is_over = true;
        // It is in the account, and gets the rest whenever it connects again.
        let is_added = self.is_sent && self.is_adding;
        vec![if is_added {
            Output::Done(Outcome::Added(self.peer.device))
        } else {
            Output::Failed(Error::Lost)
        }]
    }

    pub fn tick(&mut self, now: u64) -> Vec<Output> {
        if self.is_over || now.saturating_sub(self.last) < PATIENCE {
            return Vec::new();
        }
        self.fail(Error::TimedOut)
    }
}

fn is_hash(expected: &blake3::Hash, proof: &[u8]) -> bool {
    // Comparing with a `Hash` takes the same time, whatever it is.
    <[u8; 32]>::try_from(proof).is_ok_and(|proof| *expected == blake3::Hash::from(proof))
}

fn send(frame: &Frame) -> Result<Output> {
    serde_json::to_vec(frame)
        .map(Output::Send)
        .map_err(|_| Error::TooLarge)
}

fn send_log(log: &Log) -> Result<Vec<Output>> {
    let era = log.state().era;
    let parts = Sync::answers(log, &[])
        .into_iter()
        .filter_map(|part| match part {
            Sync::Operations {
                operations, more, ..
            } => Some(send(&Frame::Log {
                era,
                operations,
                more,
            })),
            Sync::Heads { .. } => None,
        });
    parts.collect()
}

// By address.

const REQUEST: &str = "byo-contact-request-v1";
const ANSWER: &str = "byo-contact-answer-v1";

/// Someone has asked us to be a contact.
#[derive(Clone, Debug)]
pub struct Request {
    pub id: [u8; 16],
    pub account: AccountId,
    pub name: String,
    pub log: Log,
    /// The one that has sent it.
    pub device: DeviceId,
}

/// That we have asked someone, to be kept until they answer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Asked {
    pub id: [u8; 16],
    pub account: AccountId,
}

/// For each device of someone, which can read it when it is there.
fn seal_for_all(
    me: &DeviceKeys,
    to: &Log,
    purpose: &str,
    message: &[u8],
) -> Result<Vec<(DeviceId, Vec<u8>)>> {
    let devices = to.state().devices.values().filter(|device| !device.shared);
    devices
        .map(|device| {
            Ok((
                device.id,
                keys::seal(me, &device.box_key, purpose, message)?,
            ))
        })
        .collect()
}

pub fn request(me: &DeviceKeys, log: &Log, to: &Log) -> Result<(Asked, Vec<(DeviceId, Vec<u8>)>)> {
    if !log.is_member(me) {
        return Err(Error::NotMember);
    }
    if log.account() == to.account() {
        return Err(Error::Self_);
    }
    let asked = Asked {
        id: random(),
        account: to.account(),
    };
    let mut message = Writer::default();
    message.raw(&asked.id);
    message.raw(&asked.account.0);
    message.raw(&log.account().0);
    message.raw(&log.to_bytes());
    Ok((asked.clone(), seal_for_all(me, to, REQUEST, &message.0)?))
}

pub fn read_request(me: &DeviceKeys, own: &Log, sealed: &[u8]) -> Result<Request> {
    let opened = keys::open(&me.box_key, REQUEST, sealed)?;
    // The log is in the message, and says itself whether it is right. Then it says whether the message is.
    let (id, log) = {
        let mut from = Reader::new(opened.unchecked(), "a request");
        let (id, to, account) = (
            from.array()?,
            AccountId(from.array()?),
            AccountId(from.array()?),
        );
        if to != own.account() {
            return Err(Error::WrongAccount);
        }
        (id, Log::read(&account, from.rest())?)
    };
    if log.account() == own.account() {
        return Err(Error::Self_);
    }
    let from = log
        .state()
        .devices
        .get(&opened.claims())
        .filter(|device| !device.shared)
        .ok_or(Error::NotTheirs)?;
    let (device, key) = (from.id, from.sign.clone());
    opened.verify(&key)?;
    Ok(Request {
        id,
        account: log.account(),
        name: log.state().name.clone(),
        log,
        device,
    })
}

fn answer_text(id: &[u8; 16], from: &AccountId, to: &AccountId, accept: bool) -> Vec<u8> {
    let mut text = Writer::default();
    text.raw(id);
    text.raw(&from.0);
    text.raw(&to.0);
    text.flag(accept);
    text.0
}

pub fn answer(
    me: &DeviceKeys,
    own: &Log,
    request: &Request,
    accept: bool,
) -> Result<Vec<(DeviceId, Vec<u8>)>> {
    if !own.is_member(me) {
        return Err(Error::NotMember);
    }
    seal_for_all(
        me,
        &request.log,
        ANSWER,
        &answer_text(&request.id, &own.account(), &request.account, accept),
    )
}

/// Whether they want to. `them` is the log of whom we have asked.
pub fn read_answer(me: &DeviceKeys, asked: &Asked, them: &Log, sealed: &[u8]) -> Result<bool> {
    if them.account() != asked.account {
        return Err(Error::WrongAccount);
    }
    let opened = keys::open(&me.box_key, ANSWER, sealed)?;
    let from = them
        .state()
        .devices
        .get(&opened.claims())
        .filter(|device| !device.shared)
        .ok_or(Error::NotTheirs)?;
    let message = opened.verify(&from.sign)?;
    let mut read = Reader::new(&message, "an answer");
    let (id, account, _to) = (
        read.array::<16>()?,
        AccountId(read.array()?),
        AccountId(read.array()?),
    );
    let accept = read.flag()?;
    read.end()?;
    if id == asked.id && account == asked.account {
        Ok(accept)
    } else {
        Err(Error::Unexpected)
    }
}

#[cfg(test)]
#[path = "pairing/tests.rs"]
mod tests;
