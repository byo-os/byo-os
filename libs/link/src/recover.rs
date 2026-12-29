//! Getting a piece of the recovery key from someone who has one. Both talk on the phone: the new device shows six digits, which only fit its own
//! keys, and the helper types them. As the new device has to settle on its part before it knows that of the helper, nobody in between can
//! try until the digits are the same.
//!
//! 1. The new device → its keys, signed, for which account, and a hash of a random number.
//! 2. The helper → a random number.
//! 3. The new device → its own one. Now both know the digits.
//! 4. The helper → the piece, sealed for exactly these keys.

use serde::{Deserialize, Serialize};

use crate::account::{Aim, Certificate, Device, Info};
use crate::keys::{self, DeviceKeys};
use crate::pieces::Piece;
use crate::wire::Writer;
use crate::{AccountId, Error, Result, base64ed, random};

const PIECE: &str = "byo-recover-piece-v1";
const LARGEST: usize = 64 << 10;

#[derive(Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
enum Message {
    Recover {
        device: Certificate,
        #[serde(with = "base64ed")]
        commitment: Vec<u8>,
    },
    Number {
        #[serde(with = "base64ed")]
        number: Vec<u8>,
    },
    Open {
        #[serde(with = "base64ed")]
        number: Vec<u8>,
    },
    Piece {
        #[serde(with = "base64ed")]
        sealed: Vec<u8>,
    },
}

fn write(message: &Message) -> Result<Vec<u8>> {
    serde_json::to_vec(message).map_err(|_| Error::Malformed("a message"))
}

fn read(message: &[u8]) -> Result<Message> {
    if message.len() > LARGEST {
        return Err(Error::TooLarge);
    }
    serde_json::from_slice(message).map_err(|_| Error::Unexpected)
}

fn number(bytes: &[u8]) -> Result<[u8; 32]> {
    bytes.try_into().map_err(|_| Error::Unexpected)
}

fn commitment(device: &Certificate, number: &[u8; 32]) -> [u8; 32] {
    let certificate = String::from(device.clone());
    *blake3::Hasher::new_derive_key("byo-link recover commitment v1")
        .update(number)
        .update(certificate.as_bytes())
        .finalize()
        .as_bytes()
}

fn digits(device: &Certificate, theirs: &[u8; 32], helpers: &[u8; 32]) -> String {
    let certificate = String::from(device.clone());
    let hash = blake3::Hasher::new_derive_key("byo-link recover digits v1")
        .update(theirs)
        .update(helpers)
        .update(certificate.as_bytes())
        .finalize();
    six_digits(&hash)
}

/// All are as likely, but for one part in 10^13.
pub(crate) fn six_digits(hash: &blake3::Hash) -> String {
    let number = u64::from_be_bytes(*hash.as_bytes().first_chunk().expect("32 are more than 8"));
    format!("{:06}", number % 1_000_000)
}

/// For whom a piece is.
fn whom(device: &Certificate) -> Vec<u8> {
    let mut whom = Writer::default();
    whom.raw(&device.account().0);
    whom.raw(&device.device().id.0);
    whom.raw(&device.device().transport.0);
    whom.0
}

fn seal(me: &DeviceKeys, device: &Certificate, piece: &Piece) -> Result<Vec<u8>> {
    if piece.account() != device.account() {
        return Err(Error::WrongAccount);
    }
    write(&Message::Piece {
        sealed: keys::seal_for(
            me,
            &device.device().box_key,
            &whom(device),
            PIECE,
            &piece.to_bytes(),
        )?,
    })
}

fn checked(device: Certificate) -> Result<Certificate> {
    if device.aim() == Aim::Help && device.is_first() {
        Ok(device)
    } else {
        Err(Error::Unexpected)
    }
}

/// The new device, one for each person that it asks.
#[derive(Clone, Serialize, Deserialize)]
pub struct Asking {
    device: Certificate,
    number: [u8; 32],
    digits: Option<String>,
}

impl Asking {
    pub fn new(keys: &DeviceKeys, info: &Info, account: &AccountId) -> Result<(Asking, Vec<u8>)> {
        let device = Certificate::aimed(keys, info, account, Aim::Help)?;
        let number = random();
        let message = write(&Message::Recover {
            device: device.clone(),
            commitment: commitment(&device, &number).to_vec(),
        })?;
        Ok((
            Asking {
                device,
                number,
                digits: None,
            },
            message,
        ))
    }

    /// The second message. If it comes again, only the first one counts, or someone could try until the digits are the right ones.
    pub fn message(&mut self, message: &[u8]) -> Result<Vec<u8>> {
        let Message::Number { number: helpers } = read(message)? else {
            return Err(Error::Unexpected);
        };
        let digits = digits(&self.device, &self.number, &number(&helpers)?);
        match &self.digits {
            Some(before) if *before != digits => return Err(Error::Unexpected),
            _ => self.digits = Some(digits),
        }
        write(&Message::Open {
            number: self.number.to_vec(),
        })
    }

    /// What to tell the helper, on the phone or in person.
    pub fn digits(&self) -> Option<&str> {
        self.digits.as_deref()
    }

    /// The last message. Whoever it is from: a wrong piece doesn't fit the others.
    pub fn piece(&self, keys: &DeviceKeys, message: &[u8]) -> Result<Piece> {
        let Message::Piece { sealed } = read(message)? else {
            return Err(Error::Unexpected);
        };
        let opened = keys::open_for(&keys.box_key, &whom(&self.device), PIECE, &sealed)?;
        let piece = Piece::from_bytes(opened.unchecked())?;
        if piece.account() == self.device.account() {
            Ok(piece)
        } else {
            Err(Error::WrongAccount)
        }
    }
}

/// Someone who has a piece.
#[derive(Clone, Serialize, Deserialize)]
pub struct Helping {
    device: Certificate,
    commitment: [u8; 32],
    number: [u8; 32],
    digits: Option<String>,
    wrong: u8,
    is_right: bool,
}

const TRIES: u8 = 3;

impl Helping {
    pub fn new(message: &[u8]) -> Result<(Helping, Vec<u8>)> {
        let Message::Recover { device, commitment } = read(message)? else {
            return Err(Error::Unexpected);
        };
        let helping = Helping {
            device: checked(device)?,
            commitment: number(&commitment)?,
            number: random(),
            digits: None,
            wrong: 0,
            is_right: false,
        };
        let answer = write(&Message::Number {
            number: helping.number.to_vec(),
        })?;
        Ok((helping, answer))
    }

    pub fn account(&self) -> &AccountId {
        self.device.account()
    }

    /// The name is what the device says, so it proves nothing.
    pub fn device(&self) -> &Device {
        self.device.device()
    }

    pub fn message(&mut self, message: &[u8]) -> Result<()> {
        let Message::Open { number: theirs } = read(message)? else {
            return Err(Error::Unexpected);
        };
        let theirs = number(&theirs)?;
        if commitment(&self.device, &theirs) != self.commitment {
            return Err(Error::Signature);
        }
        self.digits = Some(digits(&self.device, &theirs, &self.number));
        Ok(())
    }

    /// What someone has typed.
    pub fn enter(&mut self, typed: &str) -> Result<()> {
        if self.wrong >= TRIES {
            return Err(Error::TooManyTries);
        }
        let digits = self.digits.as_ref().ok_or(Error::Unexpected)?;
        let typed: String = typed
            .chars()
            .filter(|one| !one.is_whitespace() && *one != '-')
            .take(16)
            .collect();
        if typed == *digits {
            self.is_right = true;
            return Ok(());
        }
        self.wrong += 1;
        self.is_right = false;
        Err(if self.wrong >= TRIES {
            Error::TooManyTries
        } else {
            Error::WrongCode
        })
    }

    /// Only after the right digits.
    pub fn answer(&self, me: &DeviceKeys, piece: &Piece) -> Result<Vec<u8>> {
        if !self.is_right {
            return Err(Error::NotAllowed("the digits weren’t entered"));
        }
        seal(me, &self.device, piece)
    }
}

/// For a server: who asks, from the first message.
pub fn asked(message: &[u8]) -> Result<Certificate> {
    let Message::Recover { device, .. } = read(message)? else {
        return Err(Error::Unexpected);
    };
    checked(device)
}

/// For a server, which can't compare digits. It waits instead, and tells all devices.
pub fn answer_without_digits(me: &DeviceKeys, to: &Certificate, piece: &Piece) -> Result<Vec<u8>> {
    seal(me, to, piece)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::RecoveryKey;
    use crate::pieces::{combine, split};

    const ACCOUNT: AccountId = AccountId([5; 32]);

    fn info() -> Info {
        Info {
            name: "New Laptop".into(),
            kind: "laptop".into(),
            system: "Linux".into(),
        }
    }

    fn stored<T: Serialize + for<'de> Deserialize<'de>>(value: &T) -> T {
        serde_json::from_slice(&serde_json::to_vec(value).unwrap()).unwrap()
    }

    #[test]
    fn two_people_help() {
        let (new, helper) = (DeviceKeys::generate(), DeviceKeys::generate());
        let key = RecoveryKey::generate();
        let pieces = split(&key, &ACCOUNT, 2).unwrap();
        let mut found = Vec::new();
        for piece in &pieces {
            let (asking, first) = Asking::new(&new, &info(), &ACCOUNT).unwrap();
            let mut asking = stored(&asking);
            assert_eq!(
                asked(&first).unwrap().device().transport,
                new.transport.id()
            );
            let (mut helping, second) = Helping::new(&first).unwrap();
            assert_eq!(
                (helping.account(), &helping.device().name[..]),
                (&ACCOUNT, "New Laptop")
            );
            assert!(helping.enter("123456").is_err() && helping.answer(&helper, piece).is_err());
            let third = asking.message(&second).unwrap();
            // Again, as the mailbox gives everything until it knows that it arrived.
            assert_eq!(asking.message(&second).unwrap(), third);
            helping.message(&third).unwrap();
            let mut helping = stored(&helping);
            let digits = asking.digits().unwrap().to_owned();
            assert_eq!(digits.len(), 6);
            assert!(helping.answer(&helper, piece).is_err());
            helping
                .enter(&format!("{} {}", &digits[..3], &digits[3..]))
                .unwrap();
            found.push(
                asking
                    .piece(&new, &helping.answer(&helper, piece).unwrap())
                    .unwrap(),
            );
        }
        assert_eq!(
            *combine(&found[0], &found[1]).unwrap().to_bytes(),
            *key.to_bytes()
        );
    }

    #[test]
    fn someone_in_between() {
        let (new, eve) = (DeviceKeys::generate(), DeviceKeys::generate());
        // Eve gives the helper her own keys, and passes on the numbers.
        let (mut asking, first) = Asking::new(&new, &info(), &ACCOUNT).unwrap();
        let (mut eves, forged) = Asking::new(&eve, &info(), &ACCOUNT).unwrap();
        let (mut helping, second) = Helping::new(&forged).unwrap();
        let third = asking.message(&second).unwrap();
        assert_eq!(helping.message(&third), Err(Error::Signature));
        helping.message(&eves.message(&second).unwrap()).unwrap();
        let told = asking.digits().unwrap().to_owned();
        assert_ne!(Some(&told[..]), eves.digits());
        assert_eq!(helping.enter(&told), Err(Error::WrongCode));
        assert_eq!(helping.enter(&told), Err(Error::WrongCode));
        assert_eq!(helping.enter(&told), Err(Error::TooManyTries));
        // Then the right ones don't help either.
        assert_eq!(
            helping.enter(eves.digits().unwrap()),
            Err(Error::TooManyTries)
        );
        let piece = split(&RecoveryKey::generate(), &ACCOUNT, 2)
            .unwrap()
            .remove(0);
        assert!(helping.answer(&eve, &piece).is_err());

        // Eve can't have the device take another number until the digits are hers.
        let (_, another) = Helping::new(&first).unwrap();
        assert_eq!(asking.message(&another), Err(Error::Unexpected));
        assert_eq!(asking.digits(), Some(&told[..]));
    }

    #[test]
    fn for_exactly_these_keys() {
        let (new, other, server) = (
            DeviceKeys::generate(),
            DeviceKeys::generate(),
            DeviceKeys::generate(),
        );
        let piece = split(&RecoveryKey::generate(), &ACCOUNT, 2)
            .unwrap()
            .remove(0);
        let (asking, first) = Asking::new(&new, &info(), &ACCOUNT).unwrap();
        let message = answer_without_digits(&server, &asked(&first).unwrap(), &piece).unwrap();
        assert_eq!(asking.piece(&new, &message).unwrap(), piece);
        assert!(asking.piece(&other, &message).is_err());
        let foreign = split(&RecoveryKey::generate(), &AccountId([6; 32]), 2)
            .unwrap()
            .remove(0);
        assert_eq!(
            answer_without_digits(&server, &asked(&first).unwrap(), &foreign),
            Err(Error::WrongAccount)
        );
        // What is meant to add a device isn't a request, and the other way round.
        let certificate =
            Certificate::new(&new, &info(), &ACCOUNT, &crate::OpHash([1; 32])).unwrap();
        let wrong = write(&Message::Recover {
            device: certificate,
            commitment: vec![0; 32],
        })
        .unwrap();
        assert!(asked(&wrong).is_err() && Helping::new(&wrong).is_err());
        for text in ["", "{}", "{\"type\":\"number\",\"number\":\"\"}"] {
            assert!(
                Helping::new(text.as_bytes()).is_err()
                    && asking.clone().message(text.as_bytes()).is_err()
            );
        }
    }
}
