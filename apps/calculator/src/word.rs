//! Whole numbers of 8 to 64 bits, as programs have them. What doesn't fit is cut off.

use crate::decimal::{Error, Result};
use crate::expression::Operator;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Word {
    /// 8, 16, 32 or 64
    pub bits: u32,
    pub is_signed: bool,
}

impl Default for Word {
    fn default() -> Self {
        Self {
            bits: 64,
            is_signed: true,
        }
    }
}

impl Word {
    pub fn mask(self) -> u64 {
        u64::MAX >> (64 - self.bits)
    }

    /// The lowest bits of a number
    pub fn keep(self, number: i128) -> u64 {
        number as u64 & self.mask()
    }

    /// What the bits stand for
    pub fn value(self, bits: u64) -> i128 {
        let bits = bits & self.mask();
        let is_negative = self.is_signed && (bits >> (self.bits - 1)) & 1 == 1;
        match is_negative {
            true => i128::from(bits) - (1 << self.bits),
            false => i128::from(bits),
        }
    }

    pub fn negate(self, bits: u64) -> u64 {
        self.keep(-self.value(bits))
    }

    pub fn invert(self, bits: u64) -> u64 {
        !bits & self.mask()
    }

    pub fn rotate_left(self, bits: u64, by: u32) -> u64 {
        let by = by % self.bits;
        match by {
            0 => bits & self.mask(),
            _ => {
                let bits = bits & self.mask();
                ((bits << by) | (bits >> (self.bits - by))) & self.mask()
            }
        }
    }

    pub fn rotate_right(self, bits: u64, by: u32) -> u64 {
        self.rotate_left(bits, self.bits - by % self.bits)
    }

    /// Shifts keep the sign to the right if there is one, as in most languages.
    fn shift(self, bits: u64, count: i128, is_left: bool) -> u64 {
        let count = u32::try_from(count).unwrap_or(u32::MAX).min(self.bits);
        let value = self.value(bits);
        match is_left {
            true => self.keep(value.checked_shl(count).unwrap_or(0)),
            false => self.keep(value >> count),
        }
    }

    pub fn apply(self, operator: Operator, a: u64, b: u64) -> Result<u64> {
        let (left, right) = (self.value(a), self.value(b));
        Ok(match operator {
            Operator::Add => self.keep(left + right),
            Operator::Subtract => self.keep(left - right),
            // Only the highest bits are wrong if it is too large for this.
            Operator::Multiply => self.keep(left.wrapping_mul(right)),
            Operator::Divide | Operator::Modulo if right == 0 => {
                return Err(Error::DivisionByZero);
            }
            Operator::Divide => self.keep(left / right),
            Operator::Modulo => self.keep(left % right),
            Operator::And => a & b & self.mask(),
            Operator::Or => (a | b) & self.mask(),
            Operator::Xor => (a ^ b) & self.mask(),
            Operator::Nand => self.invert(a & b),
            Operator::Nor => self.invert(a | b),
            Operator::ShiftLeft => self.shift(a, right, true),
            Operator::ShiftRight => self.shift(a, right, false),
            Operator::Power | Operator::Root => return Err(Error::Unreadable),
        })
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Base {
    Binary,
    Octal,
    #[default]
    Decimal,
    Hexadecimal,
}

impl Base {
    pub const ALL: [Self; 4] = [Self::Hexadecimal, Self::Decimal, Self::Octal, Self::Binary];

    pub fn number(self) -> u32 {
        match self {
            Self::Binary => 2,
            Self::Octal => 8,
            Self::Decimal => 10,
            Self::Hexadecimal => 16,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Binary => "bin",
            Self::Octal => "oct",
            Self::Decimal => "dec",
            Self::Hexadecimal => "hex",
        }
    }

    pub fn by_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|b| b.name() == name)
    }

    pub fn has(self, digit: char) -> bool {
        digit.is_digit(self.number())
    }

    /// The digits of a number, in capital letters, and a sign if it needs one. Only decimal numbers have
    /// one: with the others, people want to see the bits.
    pub fn show(self, bits: u64, word: Word) -> (bool, String) {
        let bits = bits & word.mask();
        match self {
            Self::Binary => (false, format!("{bits:b}")),
            Self::Octal => (false, format!("{bits:o}")),
            Self::Hexadecimal => (false, format!("{bits:X}")),
            Self::Decimal => {
                let value = word.value(bits);
                (value < 0, value.unsigned_abs().to_string())
            }
        }
    }

    /// The bits of digits, if they fit. Decimal numbers have to be in the range that there is.
    pub fn read(self, is_negative: bool, digits: &str, word: Word) -> Option<u64> {
        let size = i128::try_from(u128::from_str_radix(digits, self.number()).ok()?).ok()?;
        let value = if is_negative { -size } else { size };
        let bits = word.keep(value);
        let fits = match self {
            Self::Decimal => word.value(bits) == value,
            _ => size <= i128::from(word.mask()),
        };
        fits.then_some(bits)
    }
}

/// The character with this number, if there is one that can be shown
pub fn character(bits: u64) -> Option<char> {
    let character = u32::try_from(bits).ok().and_then(char::from_u32)?;
    let is_shown = !character.is_control() && !character.is_whitespace();
    is_shown.then_some(character)
}

/// The bytes as text, if all of them are ASCII and there are several
pub fn letters(bits: u64) -> Option<String> {
    let bytes = bits.to_be_bytes();
    let start = bytes.iter().position(|b| *b != 0)?;
    let text = &bytes[start..];
    let is_text = text.len() > 1 && text.iter().all(|b| (0x20..0x7f).contains(b));
    is_text.then(|| text.iter().map(|b| char::from(*b)).collect())
}

/// What control characters are called
pub fn control_name(bits: u64) -> Option<&'static str> {
    const NAMES: [&str; 33] = [
        "NUL", "SOH", "STX", "ETX", "EOT", "ENQ", "ACK", "BEL", "BS", "TAB", "LF", "VT", "FF",
        "CR", "SO", "SI", "DLE", "DC1", "DC2", "DC3", "DC4", "NAK", "SYN", "ETB", "CAN", "EM",
        "SUB", "ESC", "FS", "GS", "RS", "US", "space",
    ];
    match bits {
        127 => Some("DEL"),
        _ => NAMES.get(usize::try_from(bits).ok()?).copied(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BYTE: Word = Word {
        bits: 8,
        is_signed: true,
    };
    const UNSIGNED: Word = Word {
        bits: 8,
        is_signed: false,
    };
    const LONG: Word = Word {
        bits: 64,
        is_signed: true,
    };

    #[test]
    fn values() {
        assert_eq!(BYTE.value(0xff), -1);
        assert_eq!(BYTE.value(0x80), -128);
        assert_eq!(UNSIGNED.value(0xff), 255);
        assert_eq!(LONG.value(u64::MAX), -1);
        assert_eq!(LONG.value(1 << 63), i64::MIN.into());
        assert_eq!(BYTE.keep(300), 44);
        assert_eq!(BYTE.keep(-1), 0xff);
        assert_eq!(BYTE.negate(1), 0xff);
        assert_eq!(BYTE.negate(0x80), 0x80);
        assert_eq!(UNSIGNED.negate(1), 0xff);
    }

    #[test]
    fn arithmetic() {
        let signed = |op, a: i128, b: i128| {
            let bits = BYTE.apply(op, BYTE.keep(a), BYTE.keep(b));
            bits.map(|bits| BYTE.value(bits))
        };
        assert_eq!(signed(Operator::Add, 127, 1), Ok(-128));
        assert_eq!(signed(Operator::Subtract, -128, 1), Ok(127));
        assert_eq!(signed(Operator::Multiply, 16, 16), Ok(0));
        assert_eq!(signed(Operator::Divide, -7, 2), Ok(-3));
        assert_eq!(signed(Operator::Divide, -128, -1), Ok(-128));
        assert_eq!(signed(Operator::Modulo, -7, 2), Ok(-1));
        assert_eq!(signed(Operator::Modulo, 7, 0), Err(Error::DivisionByZero));
        assert_eq!(UNSIGNED.apply(Operator::Divide, 0xff, 2), Ok(127));
        let unsigned = Word {
            bits: 64,
            is_signed: false,
        };
        assert_eq!(
            unsigned.apply(Operator::Multiply, u64::MAX, u64::MAX),
            Ok(1)
        );
    }

    #[test]
    fn logic() {
        let apply = |op, a, b| UNSIGNED.apply(op, a, b).unwrap();
        assert_eq!(apply(Operator::And, 0b1100, 0b1010), 0b1000);
        assert_eq!(apply(Operator::Or, 0b1100, 0b1010), 0b1110);
        assert_eq!(apply(Operator::Xor, 0b1100, 0b1010), 0b0110);
        assert_eq!(apply(Operator::Nand, 0b1100, 0b1010), 0b1111_0111);
        assert_eq!(apply(Operator::Nor, 0b1100, 0b1010), 0b1111_0001);
        assert_eq!(UNSIGNED.invert(0), 0xff);
    }

    #[test]
    fn shifts() {
        let left = |word: Word, a, b| word.apply(Operator::ShiftLeft, a, b).unwrap();
        let right = |word: Word, a, b| word.apply(Operator::ShiftRight, a, b).unwrap();
        assert_eq!(left(UNSIGNED, 0x81, 1), 0x02);
        assert_eq!(left(UNSIGNED, 0x81, 8), 0);
        assert_eq!(left(LONG, 1, 63), 1 << 63);
        assert_eq!(left(LONG, 1, 64), 0);
        assert_eq!(right(UNSIGNED, 0x80, 3), 0x10);
        assert_eq!(right(BYTE, 0x80, 3), 0xf0, "with its sign");
        assert_eq!(right(BYTE, 0x80, 100), 0xff);
        assert_eq!(right(UNSIGNED, 0x80, 200), 0);
        assert_eq!(UNSIGNED.rotate_left(0x81, 1), 0x03);
        assert_eq!(UNSIGNED.rotate_right(0x81, 1), 0xc0);
        assert_eq!(UNSIGNED.rotate_right(0x81, 8), 0x81);
        assert_eq!(LONG.rotate_right(1, 1), 1 << 63);
    }

    #[test]
    fn bases() {
        assert_eq!(Base::Hexadecimal.show(0xfe, BYTE), (false, "FE".into()));
        assert_eq!(Base::Decimal.show(0xfe, BYTE), (true, "2".into()));
        assert_eq!(Base::Decimal.show(0xfe, UNSIGNED), (false, "254".into()));
        assert_eq!(Base::Binary.show(5, BYTE), (false, "101".into()));
        assert_eq!(Base::Octal.show(64, BYTE), (false, "100".into()));
        assert_eq!(Base::Hexadecimal.read(false, "ff", BYTE), Some(0xff));
        assert_eq!(Base::Hexadecimal.read(false, "100", BYTE), None);
        assert_eq!(Base::Decimal.read(false, "128", BYTE), None);
        assert_eq!(Base::Decimal.read(true, "128", BYTE), Some(0x80));
        assert_eq!(Base::Decimal.read(false, "255", UNSIGNED), Some(0xff));
        assert_eq!(Base::Decimal.read(true, "1", UNSIGNED), None);
        assert_eq!(Base::Binary.read(false, "12", BYTE), None);
    }

    #[test]
    fn characters() {
        assert_eq!(character(0x41), Some('A'));
        assert_eq!(character(0x1f986), Some('🦆'));
        assert_eq!(character(0xd800), None);
        assert_eq!(character(10), None);
        assert_eq!(control_name(10), Some("LF"));
        assert_eq!(control_name(32), Some("space"));
        assert_eq!(control_name(33), None);
        assert_eq!(letters(0x4869), Some("Hi".into()));
        assert_eq!(letters(0x41), None);
        assert_eq!(letters(0x4100), None);
    }
}
