//! Numbers with a decimal point, so that 0.1 is exactly that.
//!
//! They have up to 60 digits, which is more than what is ever shown. What gets lost by rounding stays
//! in those that nobody sees.

use byo_kit::tr;
use std::cmp::Ordering;

/// How many digits a number has at most
pub const DIGITS: usize = 60;

/// How many of them are right after many steps, for those that aren't exact
pub const SURE: usize = 50;

/// Numbers of 10^10000 and more are too large, and those that are as small are 0.
const RANGE: i64 = 9999;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// It can't be read, or something is missing.
    Unreadable,
    DivisionByZero,
    /// There is no real number that is this.
    NotReal,
    /// Such as the tangent of 90°
    Undefined,
    Overflow,
    /// A factorial of something else than 0, 1, 2 and so on
    NotWhole,
    /// An angle of which nobody could say where on the circle it is
    TooLarge,
}

impl Error {
    pub fn text(self) -> &'static str {
        match self {
            Self::Unreadable => tr!("Invalid expression"),
            Self::DivisionByZero => tr!("Can’t divide by zero"),
            Self::NotReal => tr!("Not a real number"),
            // Translators: The result of a calculation such as 0 ÷ 0
            Self::Undefined => tr!("Undefined"),
            Self::Overflow => tr!("Too large"),
            Self::NotWhole => tr!("Whole numbers from 0 only"),
            Self::TooLarge => tr!("Angle too large"),
        }
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// `digits` as a whole number, times 10^`exponent`. There are no zeros at either end of the digits, so
/// there is only one way to write a number. 0 has none.
#[derive(Debug, Clone)]
pub struct Decimal {
    is_negative: bool,
    digits: Vec<u8>,
    exponent: i64,
    /// Nothing was lost by rounding.
    is_exact: bool,
}

impl PartialEq for Decimal {
    fn eq(&self, other: &Self) -> bool {
        self.compare(other) == Ordering::Equal
    }
}

/// What is left of a number while it is divided. The first is for divisors that fit, and much faster.
enum Rest<'a> {
    Short(u64, u64),
    Long(Vec<u8>, &'a [u8]),
}

impl<'a> Rest<'a> {
    fn new(divisor: &'a [u8]) -> Self {
        match divisor.len() <= 17 {
            true => {
                let number = divisor.iter().fold(0, |n, d| n * 10 + u64::from(*d));
                Self::Short(0, number)
            }
            false => Self::Long(Vec::new(), divisor),
        }
    }

    fn is_zero(&self) -> bool {
        match self {
            Self::Short(rest, _) => *rest == 0,
            Self::Long(rest, _) => rest.is_empty(),
        }
    }

    /// Take the next digit, and say how often the divisor fits.
    fn next(&mut self, digit: u8) -> u8 {
        match self {
            Self::Short(rest, divisor) => {
                *rest = *rest * 10 + u64::from(digit);
                let count = *rest / *divisor;
                *rest %= *divisor;
                count as u8
            }
            Self::Long(rest, divisor) => {
                if digit != 0 || !rest.is_empty() {
                    rest.push(digit);
                }
                let mut count = 0;
                while compare_whole(rest, divisor) != Ordering::Less {
                    subtract(rest, divisor);
                    let zeros = rest.iter().take_while(|d| **d == 0).count();
                    rest.drain(..zeros);
                    count += 1;
                }
                count
            }
        }
    }
}

/// Whole numbers without zeros at the start
fn compare_whole(a: &[u8], b: &[u8]) -> Ordering {
    a.len().cmp(&b.len()).then_with(|| a.cmp(b))
}

/// `a` has to be at least as large.
fn subtract(a: &mut [u8], b: &[u8]) {
    let mut borrow = 0;
    let more = b.iter().rev().copied().chain(std::iter::repeat(0));
    for (digit, less) in a.iter_mut().rev().zip(more) {
        let less = less + borrow;
        borrow = u8::from(*digit < less);
        *digit = *digit + borrow * 10 - less;
    }
}

/// `b` has to be no longer than `a`.
fn add(a: &mut Vec<u8>, b: &[u8]) {
    let mut carry = 0;
    let more = b.iter().rev().copied().chain(std::iter::repeat(0));
    for (digit, more) in a.iter_mut().rev().zip(more) {
        let sum = *digit + more + carry;
        carry = sum / 10;
        *digit = sum % 10;
    }
    if carry > 0 {
        a.insert(0, carry);
    }
}

impl From<i32> for Decimal {
    fn from(number: i32) -> Self {
        Self::from_whole(number.into())
    }
}

impl From<i64> for Decimal {
    fn from(number: i64) -> Self {
        Self::from_whole(number.into())
    }
}

impl Decimal {
    fn new(is_negative: bool, digits: Vec<u8>, exponent: i64, is_exact: bool) -> Result<Self> {
        let mut number = Self {
            is_negative,
            digits,
            exponent,
            is_exact,
        };
        number.trim();
        let number = number.rounded(DIGITS);
        match number.magnitude() {
            m if m > RANGE => Err(Error::Overflow),
            m if m < -RANGE => Ok(Self {
                is_exact: false,
                ..Self::zero()
            }),
            _ => Ok(number),
        }
    }

    pub fn zero() -> Self {
        Self {
            is_negative: false,
            digits: Vec::new(),
            exponent: 0,
            is_exact: true,
        }
    }

    pub fn one() -> Self {
        Self::from_whole(1)
    }

    pub fn from_whole(number: i128) -> Self {
        let text = number.unsigned_abs().to_string();
        let mut number = Self {
            is_negative: number < 0,
            digits: text.bytes().map(|b| b - b'0').collect(),
            exponent: 0,
            is_exact: true,
        };
        number.trim();
        number
    }

    /// Only about 16 digits are right.
    pub fn from_f64(number: f64) -> Result<Self> {
        let number = Self::parse(&format!("{number:.17e}"))?;
        Ok(number.inexact())
    }

    /// Digits with at most one point, and an exponent after an `e`, if there is one
    pub fn parse(text: &str) -> Result<Self> {
        let (is_negative, text) = match text.strip_prefix('-') {
            Some(rest) => (true, rest),
            None => (false, text),
        };
        let (number, exponent) = text.split_once(['e', 'E']).unwrap_or((text, "0"));
        // Those that aren't finished yet have nothing or only a sign there.
        let exponent = match exponent {
            "" | "-" | "+" => 0,
            // All that don't fit are far too large anyway.
            _ => exponent.parse::<i32>().map_err(|_| Error::Overflow)?,
        };
        let (whole, part) = number.split_once('.').unwrap_or((number, ""));
        let is_number = !(whole.is_empty() && part.is_empty())
            && whole
                .bytes()
                .chain(part.bytes())
                .all(|b| b.is_ascii_digit());
        if !is_number {
            return Err(Error::Unreadable);
        }
        let digits = whole.bytes().chain(part.bytes()).map(|b| b - b'0');
        let exponent = i64::from(exponent) - part.len() as i64;
        Self::new(is_negative, digits.collect(), exponent, true)
    }

    /// All digits, as [`Self::parse`] reads them
    pub fn plain(&self) -> String {
        let sign = if self.is_negative { "-" } else { "" };
        let digits: String = self.digits.iter().map(|d| char::from(b'0' + d)).collect();
        match self.exponent {
            _ if self.is_zero() => "0".into(),
            0 => format!("{sign}{digits}"),
            exponent => format!("{sign}{digits}e{exponent}"),
        }
    }

    fn trim(&mut self) {
        let zeros = self.digits.iter().take_while(|d| **d == 0).count();
        self.digits.drain(..zeros);
        while self.digits.last() == Some(&0) {
            self.digits.pop();
            self.exponent += 1;
        }
        if self.digits.is_empty() {
            self.exponent = 0;
            self.is_negative = false;
        }
    }

    /// With at most `count` digits, but at least one
    pub fn rounded(&self, count: usize) -> Self {
        let mut number = self.clone();
        let Some(next) = number.digits.get(count).copied() else {
            return number;
        };
        number.exponent += (number.digits.len() - count) as i64;
        number.digits.truncate(count);
        number.is_exact = false;
        if next >= 5 {
            // Nines become zeros, and those go away.
            while number.digits.last() == Some(&9) {
                number.digits.pop();
                number.exponent += 1;
            }
            match number.digits.last_mut() {
                Some(last) => *last += 1,
                None => number.digits.push(1),
            }
        }
        number.trim();
        number
    }

    pub fn digits(&self) -> &[u8] {
        &self.digits
    }

    pub fn is_zero(&self) -> bool {
        self.digits.is_empty()
    }

    pub fn is_negative(&self) -> bool {
        self.is_negative
    }

    pub fn is_whole(&self) -> bool {
        self.exponent >= 0
    }

    /// The exponent of the first digit: 2 for 100 to 999
    pub fn magnitude(&self) -> i64 {
        match self.is_zero() {
            true => 0,
            false => self.digits.len() as i64 - 1 + self.exponent,
        }
    }

    pub fn inexact(mut self) -> Self {
        self.is_exact = false;
        self
    }

    /// Take it as it is, so that small differences to others count.
    pub fn exact(mut self) -> Self {
        self.is_exact = true;
        self
    }

    pub fn abs(&self) -> Self {
        Self {
            is_negative: false,
            ..self.clone()
        }
    }

    pub fn negated(&self) -> Self {
        Self {
            is_negative: !self.is_negative && !self.is_zero(),
            ..self.clone()
        }
    }

    /// Times 10^`by`
    pub fn scaled(&self, by: i64) -> Result<Self> {
        let digits = self.digits.clone();
        Self::new(self.is_negative, digits, self.exponent + by, self.is_exact)
    }

    pub fn compare(&self, other: &Self) -> Ordering {
        let sign = |n: &Self| match (n.is_zero(), n.is_negative) {
            (true, _) => 0,
            (_, true) => -1,
            _ => 1,
        };
        let size = || {
            let by_magnitude = self.magnitude().cmp(&other.magnitude());
            // Both start at the same place then, so this is right for digits of any length.
            by_magnitude.then_with(|| self.digits.cmp(&other.digits))
        };
        match (sign(self), sign(other)) {
            (a, b) if a != b => a.cmp(&b),
            (0, _) => Ordering::Equal,
            (-1, _) => size().reverse(),
            _ => size(),
        }
    }

    pub fn is_less(&self, other: &Self) -> bool {
        self.compare(other) == Ordering::Less
    }

    /// The digits, with the last one at 10^`exponent`, which has to be no more than ours
    fn aligned(&self, exponent: i64) -> Vec<u8> {
        let mut digits = self.digits.clone();
        let zeros = (self.exponent - exponent).max(0) as usize;
        digits.resize(digits.len() + zeros, 0);
        digits
    }

    pub fn plus(&self, other: &Self) -> Result<Self> {
        let is_exact = self.is_exact && other.is_exact;
        let as_it_is = |number: &Self| Self {
            is_exact,
            ..number.clone()
        };
        if self.is_zero() {
            return Ok(as_it_is(other));
        }
        if other.is_zero() {
            return Ok(as_it_is(self));
        }
        let (large, small) = match self.abs().is_less(&other.abs()) {
            true => (other, self),
            false => (self, other),
        };
        if large.magnitude() - small.magnitude() > DIGITS as i64 + 2 {
            return Ok(large.clone().inexact());
        }
        let exponent = large.exponent.min(small.exponent);
        let mut digits = large.aligned(exponent);
        let less = small.aligned(exponent);
        let is_sum = large.is_negative == small.is_negative;
        match is_sum {
            true => add(&mut digits, &less),
            false => subtract(&mut digits, &less),
        }
        let result = Self::new(large.is_negative, digits, exponent, is_exact)?;
        // What is left if two numbers were almost the same is only what was rounded. So 1 ÷ 3 × 3 − 1
        // is 0.
        let is_noise = !is_sum && !is_exact && large.magnitude() - result.magnitude() > SURE as i64;
        Ok(match is_noise {
            true => Self::zero().inexact(),
            false => result,
        })
    }

    pub fn minus(&self, other: &Self) -> Result<Self> {
        self.plus(&other.negated())
    }

    pub fn times(&self, other: &Self) -> Result<Self> {
        let mut sums = vec![0_u32; self.digits.len() + other.digits.len()];
        for (i, a) in self.digits.iter().enumerate() {
            for (j, b) in other.digits.iter().enumerate() {
                sums[i + j + 1] += u32::from(*a) * u32::from(*b);
            }
        }
        let mut carry = 0;
        for sum in sums.iter_mut().rev() {
            let all = *sum + carry;
            carry = all / 10;
            *sum = all % 10;
        }
        Self::new(
            self.is_negative != other.is_negative,
            sums.into_iter().map(|d| d as u8).collect(),
            self.exponent + other.exponent,
            self.is_exact && other.is_exact,
        )
    }

    pub fn over(&self, other: &Self) -> Result<Self> {
        if other.is_zero() {
            return Err(Error::DivisionByZero);
        }
        let mut is_exact = self.is_exact && other.is_exact;
        let mut rest = Rest::new(&other.digits);
        let mut digits = Vec::new();
        let mut taken = 0;
        loop {
            let next = self.digits.get(taken).copied();
            if next.is_none() && rest.is_zero() {
                break;
            }
            // Two more than needed, for the rounding
            if digits.len() == DIGITS + 2 {
                is_exact = false;
                break;
            }
            taken += 1;
            let digit = rest.next(next.unwrap_or(0));
            if digit != 0 || !digits.is_empty() {
                digits.push(digit);
            }
        }
        let shift = taken as i64 - self.digits.len() as i64;
        let exponent = self.exponent - other.exponent - shift;
        let is_negative = self.is_negative != other.is_negative;
        Self::new(is_negative, digits, exponent, is_exact)
    }

    /// The closest whole number
    pub fn nearest(&self) -> Self {
        match self.magnitude() + 1 {
            _ if self.is_whole() => self.clone(),
            count if count > 0 => Self {
                is_exact: true,
                ..self.rounded(count as usize)
            },
            0 if self.digits[0] >= 5 => Self::from(if self.is_negative { -1 } else { 1 }),
            _ => Self::zero(),
        }
    }

    /// Without what is after the point
    pub fn truncated(&self) -> Self {
        if self.is_whole() {
            return self.clone();
        }
        let count = (self.magnitude() + 1).max(0) as usize;
        let mut number = self.clone();
        number.digits.truncate(count);
        number.exponent = 0;
        number.trim();
        number
    }

    /// If it is a whole number that isn't too large
    pub fn to_whole(&self) -> Option<i128> {
        if !self.is_whole() || self.magnitude() > 36 {
            return None;
        }
        let digits = self.aligned(0);
        let number = digits.iter().fold(0, |n, d| n * 10 + i128::from(*d));
        Some(if self.is_negative { -number } else { number })
    }

    /// For a first guess. It has to be one that isn't very large or small.
    pub fn to_f64(&self) -> f64 {
        self.rounded(17).plain().parse().unwrap_or(0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(text: &str) -> Decimal {
        Decimal::parse(text).unwrap()
    }

    #[track_caller]
    fn same(a: Result<Decimal>, b: &str) {
        assert_eq!(a.unwrap().plain(), d(b).plain());
    }

    #[test]
    fn reading() {
        assert_eq!(d("001.500").plain(), "15e-1");
        assert_eq!(d("-0.0").plain(), "0");
        assert_eq!(d("1e").plain(), "1");
        assert_eq!(d("1200").plain(), "12e2");
        assert_eq!(d(".5").plain(), "5e-1");
        assert_eq!(d("5."), d("5"));
        assert_eq!(d("1.5E-3"), d("0.0015"));
        for text in ["", ".", "1.2.3", "a", "--1", "e5"] {
            assert_eq!(Decimal::parse(text), Err(Error::Unreadable), "{text}");
        }
        assert_eq!(Decimal::parse("1e10000"), Err(Error::Overflow));
        assert_eq!(Decimal::parse("1e99999999999"), Err(Error::Overflow));
        assert_eq!(d("1e-10000"), Decimal::zero());
        assert_eq!(d(&"9".repeat(61)), d("1e61"));
    }

    #[test]
    fn sums() {
        same(d("0.1").plus(&d("0.2")), "0.3");
        same(d("1").minus(&d("0.9")), "0.1");
        same(d("999").plus(&d("1")), "1000");
        same(d("1000").minus(&d("1")), "999");
        same(d("5").minus(&d("7")), "-2");
        same(d("-5").plus(&d("-7.25")), "-12.25");
        same(d("3").minus(&d("3")), "0");
        same(d("0").minus(&d("3")), "-3");
        same(
            d("1e30").plus(&d("1e-20")),
            "1000000000000000000000000000000.00000000000000000001",
        );
        same(d("1e100").plus(&d("1")), "1e100");
        same(d("1").minus(&d("1e100")), "-1e100");
    }

    #[test]
    fn products() {
        same(d("1.1").times(&d("1.1")), "1.21");
        same(
            d("99999999999").times(&d("99999999999")),
            "9999999999800000000001",
        );
        same(d("-3").times(&d("0")), "0");
        same(d("-3").times(&d("-0.5")), "1.5");
        assert_eq!(d("1e6000").times(&d("1e6000")), Err(Error::Overflow));
        same(d("1e-6000").times(&d("1e-6000")), "0");
    }

    #[test]
    fn quotients() {
        same(d("1").over(&d("8")), "0.125");
        same(d("1").over(&d("3")), &format!("0.{}", "3".repeat(60)));
        same(d("2").over(&d("3")), &format!("0.{}7", "6".repeat(59)));
        same(d("-6").over(&d("0.03")), "-200");
        same(d("0").over(&d("3")), "0");
        same(d("1000").over(&d("10")), "100");
        // With a divisor that is longer than a machine word
        same(
            d("121932631137021795226185032733622923332237463801111263526900")
                .over(&d("123456789012345678901234567890")),
            "987654321098765432109876543210",
        );
        same(
            d("1").over(&d("100000000000000000000000001")),
            "9999999999999999999999999900000000000000000000000001e-78",
        );
        assert_eq!(d("1").over(&d("0")), Err(Error::DivisionByZero));
        assert_eq!(d("0").over(&d("0")), Err(Error::DivisionByZero));
    }

    #[test]
    fn what_was_rounded_does_not_show() {
        let third = d("1").over(&d("3")).unwrap();
        let one = third.times(&d("3")).unwrap();
        assert_eq!(one.rounded(32), d("1"));
        same(one.minus(&d("1")), "0");
        // Nothing was rounded here.
        same(d("1").plus(&d("1e-55")).unwrap().minus(&d("1")), "1e-55");
    }

    #[test]
    fn rounding() {
        assert_eq!(d("12345").rounded(3), d("12300"));
        assert_eq!(d("12355").rounded(4), d("12360"));
        assert_eq!(d("9996").rounded(3), d("10000"));
        assert_eq!(d("0.5").nearest(), d("1"));
        assert_eq!(d("-0.5").nearest(), d("-1"));
        assert_eq!(d("0.49").nearest(), d("0"));
        assert_eq!(d("0.05").nearest(), d("0"));
        assert_eq!(d("99.5").nearest(), d("100"));
        assert_eq!(d("-2.9").truncated(), d("-2"));
        assert_eq!(d("100.9").truncated(), d("100"));
        assert_eq!(d("0.9").truncated(), d("0"));
    }

    #[test]
    fn whole_numbers() {
        assert_eq!(d("1200").to_whole(), Some(1200));
        assert_eq!(d("-7").to_whole(), Some(-7));
        assert_eq!(d("0").to_whole(), Some(0));
        assert_eq!(d("0.5").to_whole(), None);
        assert_eq!(d("1e40").to_whole(), None);
        assert_eq!(Decimal::from_whole(-120), d("-120"));
    }

    #[test]
    fn order() {
        let all = [
            "-1e5", "-20", "-3", "-0.1", "0", "1e-9", "0.1", "0.11", "0.2", "3", "20", "1e5",
        ];
        for (i, a) in all.iter().enumerate() {
            for (j, b) in all.iter().enumerate() {
                assert_eq!(d(a).compare(&d(b)), i.cmp(&j), "{a} {b}");
            }
        }
    }
}
