//! The recovery key in pieces, any two of which are enough (Shamir's scheme over GF(256)). A single one fits every key, so it says nothing.

use zeroize::{Zeroize, Zeroizing};

use crate::account::Log;
use crate::keys::{self, BoxPublic, BoxSecret, DeviceKeys, RecoveryKey};
use crate::wire::Reader;
use crate::{AccountId, Error, Result, random};

const SEALED: &str = "byo-recovery-piece-v1";
const VERSION: u8 = 1;
const MOST: usize = 16;

/// Each byte of the key is where a line of its own crosses 0. A piece is a point on each of them.
#[derive(Clone, PartialEq, Eq)]
pub struct Piece {
    account: AccountId,
    /// The same for all that were made at once.
    set: [u8; 8],
    /// Never 0, which would be the key.
    index: u8,
    check: [u8; 16],
    points: Zeroizing<[u8; 32]>,
}

impl std::fmt::Debug for Piece {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Piece({} of {})", self.index, self.account)
    }
}

/// Multiplies in GF(256) as AES has it, with the same steps whatever the numbers are.
fn times(mut one: u8, mut two: u8) -> u8 {
    let mut product = 0;
    for _ in 0..8 {
        product ^= one & (two & 1).wrapping_neg();
        let carry = (one >> 7).wrapping_neg();
        one = (one << 1) ^ (0x1b & carry);
        two >>= 1;
    }
    product
}

/// 1 / number, which is its 254th power. Only for indexes.
fn inverse(number: u8) -> u8 {
    let mut result = 1;
    for _ in 0..254 {
        result = times(result, number);
    }
    result
}

/// So that two pieces that don't belong together are noticed. It is a hash of 256 random bits, so nobody can find these with it.
fn check(key: &[u8; 32], account: &AccountId, set: &[u8; 8]) -> [u8; 16] {
    let hash = blake3::Hasher::new_derive_key("byo-link checksum of pieces v1")
        .update(&account.0)
        .update(set)
        .update(key)
        .finalize();
    *hash.as_bytes().first_chunk().expect("32 are more than 16")
}

/// All are one set, which has nothing to do with earlier ones.
pub fn split(key: &RecoveryKey, account: &AccountId, count: usize) -> Result<Vec<Piece>> {
    if !(2..=MOST).contains(&count) {
        return Err(Error::Malformed("the number of pieces"));
    }
    let secret = key.to_bytes();
    let slope: Zeroizing<[u8; 32]> = Zeroizing::new(random());
    let set = random();
    let check = check(&secret, account, &set);
    let piece = |index: u8| {
        let mut points = Zeroizing::new([0; 32]);
        for (point, (start, slope)) in points.iter_mut().zip(secret.iter().zip(slope.iter())) {
            *point = start ^ times(*slope, index);
        }
        Piece {
            account: *account,
            set,
            index,
            check,
            points,
        }
    };
    Ok((1..=count as u8).map(piece).collect())
}

pub fn combine(one: &Piece, two: &Piece) -> Result<RecoveryKey> {
    if one.account != two.account
        || one.set != two.set
        || one.check != two.check
        || one.index == two.index
    {
        return Err(Error::OtherPieces);
    }
    // Where the line through both points crosses 0.
    let apart = inverse(one.index ^ two.index);
    let (first, second) = (times(two.index, apart), times(one.index, apart));
    let mut secret = Zeroizing::new([0; 32]);
    for (byte, (one, two)) in secret
        .iter_mut()
        .zip(one.points.iter().zip(two.points.iter()))
    {
        *byte = times(*one, first) ^ times(*two, second);
    }
    if check(&secret, &one.account, &one.set) != one.check {
        return Err(Error::OtherPieces);
    }
    Ok(RecoveryKey::from_bytes(&secret))
}

impl Piece {
    pub fn account(&self) -> &AccountId {
        &self.account
    }

    pub fn index(&self) -> u8 {
        self.index
    }

    pub fn set(&self) -> &[u8; 8] {
        &self.set
    }

    pub fn to_bytes(&self) -> Zeroizing<Vec<u8>> {
        let mut bytes = Zeroizing::new(Vec::with_capacity(90));
        bytes.push(VERSION);
        bytes.extend_from_slice(&self.account.0);
        bytes.extend_from_slice(&self.set);
        bytes.push(self.index);
        bytes.extend_from_slice(&self.check);
        bytes.extend_from_slice(&self.points[..]);
        bytes
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Piece> {
        let mut from = Reader::new(bytes, "a piece of a recovery key");
        if from.u8()? != VERSION {
            return Err(Error::Newer);
        }
        let (account, set, index, check) = (
            AccountId(from.array()?),
            from.array()?,
            from.u8()?,
            from.array()?,
        );
        let mut points = from.array()?;
        let piece = Piece {
            account,
            set,
            index,
            check,
            points: Zeroizing::new(points),
        };
        points.zeroize();
        if !(1..=MOST as u8).contains(&index) {
            return Err(from.wrong());
        }
        from.end()?;
        Ok(piece)
    }

    /// For one device of whoever keeps it.
    pub fn seal(&self, me: &DeviceKeys, holder: &BoxPublic) -> Result<Vec<u8>> {
        keys::seal(me, holder, SEALED, &self.to_bytes())
    }

    /// `owner` is the log of the person whose key this is. Only their own devices can give out pieces of it.
    pub fn open(with: &BoxSecret, sealed: &[u8], owner: &Log) -> Result<Piece> {
        let opened = keys::open(with, SEALED, sealed)?;
        let from = owner
            .state()
            .devices
            .get(&opened.claims())
            .filter(|device| !device.shared)
            .ok_or(Error::UnknownDevice)?;
        let piece = Piece::from_bytes(&Zeroizing::new(opened.verify(&from.sign)?))?;
        if piece.account == owner.account() {
            Ok(piece)
        } else {
            Err(Error::WrongAccount)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::account::Info;
    use crate::testing::Dice;

    const ACCOUNT: AccountId = AccountId([5; 32]);

    #[test]
    fn numbers() {
        assert_eq!(times(0x57, 0x83), 0xc1);
        assert_eq!(times(0x57, 0x13), 0xfe);
        for number in 1..=255 {
            assert_eq!(times(number, inverse(number)), 1);
            assert_eq!(times(number, 1), number);
            assert_eq!(times(0, number), 0);
        }
        let mut dice = Dice::new(1);
        for _ in 0..500 {
            let (a, b, c) = (dice.next() as u8, dice.next() as u8, dice.next() as u8);
            assert_eq!(times(a, b), times(b, a));
            assert_eq!(times(a, b ^ c), times(a, b) ^ times(a, c));
        }
    }

    #[test]
    fn any_two() {
        let key = RecoveryKey::generate();
        let pieces = split(&key, &ACCOUNT, 5).unwrap();
        for one in &pieces {
            for two in &pieces {
                match combine(one, two) {
                    Ok(found) => assert!(one != two && *found.to_bytes() == *key.to_bytes()),
                    Err(error) => assert!(one == two && error == Error::OtherPieces),
                }
            }
        }
        assert!(split(&key, &ACCOUNT, 1).is_err() && split(&key, &ACCOUNT, 17).is_err());
    }

    /// For each other key, there is a slope that gives the same points, and all are as likely.
    #[test]
    fn one_piece_fits_every_key() {
        let piece = split(&RecoveryKey::from_bytes(&[7; 32]), &ACCOUNT, 2)
            .unwrap()
            .remove(1);
        let mut dice = Dice::new(2);
        for _ in 0..200 {
            let key = dice.next() as u8;
            for point in piece.points.iter() {
                let slope = times(point ^ key, inverse(piece.index));
                assert_eq!(key ^ times(slope, piece.index), *point);
            }
        }
    }

    #[test]
    fn of_different_sets() {
        let key = RecoveryKey::generate();
        let (old, new) = (
            split(&key, &ACCOUNT, 2).unwrap(),
            split(&key, &ACCOUNT, 2).unwrap(),
        );
        assert_eq!(combine(&old[0], &new[1]).err(), Some(Error::OtherPieces));
        // Also if someone says that they belong together.
        let forged = Piece {
            set: old[0].set,
            check: old[0].check,
            ..new[1].clone()
        };
        assert_eq!(combine(&old[0], &forged).err(), Some(Error::OtherPieces));
        let elsewhere = Piece {
            account: AccountId([6; 32]),
            ..old[1].clone()
        };
        assert_eq!(combine(&old[0], &elsewhere).err(), Some(Error::OtherPieces));
    }

    #[test]
    fn sealed_for_someone() {
        let info = Info {
            name: "One".into(),
            kind: "laptop".into(),
            system: String::new(),
        };
        let (ana, ben) = (DeviceKeys::generate(), DeviceKeys::generate());
        let key = RecoveryKey::generate();
        let log = Log::create(&ana, &info, &key, "Ana", 1).unwrap();
        let bens = Log::create(&ben, &info, &RecoveryKey::generate(), "Ben", 1).unwrap();
        let piece = split(&key, &log.account(), 2).unwrap().remove(0);
        let sealed = piece.seal(&ana, ben.box_key.public()).unwrap();
        assert_eq!(Piece::open(&ben.box_key, &sealed, &log).unwrap(), piece);
        assert!(Piece::open(&ana.box_key, &sealed, &log).is_err());
        assert_eq!(
            Piece::open(&ben.box_key, &sealed, &bens).err(),
            Some(Error::UnknownDevice)
        );
        // From a real person, but about someone else.
        let foreign = piece.seal(&ben, ben.box_key.public()).unwrap();
        assert_eq!(
            Piece::open(&ben.box_key, &foreign, &bens).err(),
            Some(Error::WrongAccount)
        );
        for length in 0..piece.to_bytes().len() {
            assert!(Piece::from_bytes(&piece.to_bytes()[..length]).is_err());
        }
    }
}
