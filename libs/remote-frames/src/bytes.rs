//! Numbers and text in bytes. Reading never panics, whatever is there.

use std::fmt;

/// What came can't be right.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Broken(pub &'static str);

impl fmt::Display for Broken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid data: {}", self.0)
    }
}

impl std::error::Error for Broken {}

impl From<Broken> for std::io::Error {
    fn from(broken: Broken) -> Self {
        Self::new(std::io::ErrorKind::InvalidData, broken)
    }
}

pub struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self(data)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// All that is left
    pub fn rest(&mut self) -> &'a [u8] {
        std::mem::take(&mut self.0)
    }

    pub fn take(&mut self, count: usize) -> Result<&'a [u8], Broken> {
        if count > self.0.len() {
            return Err(Broken("it ends too early"));
        }
        let (part, rest) = self.0.split_at(count);
        self.0 = rest;
        Ok(part)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], Broken> {
        let part = self.take(N)?;
        Ok(part.try_into().expect("it has this length"))
    }

    pub fn u8(&mut self) -> Result<u8, Broken> {
        Ok(self.array::<1>()?[0])
    }

    pub fn bool(&mut self) -> Result<bool, Broken> {
        Ok(self.u8()? != 0)
    }

    pub fn u16(&mut self) -> Result<u16, Broken> {
        self.array().map(u16::from_le_bytes)
    }

    pub fn u32(&mut self) -> Result<u32, Broken> {
        self.array().map(u32::from_le_bytes)
    }

    pub fn u64(&mut self) -> Result<u64, Broken> {
        self.array().map(u64::from_le_bytes)
    }

    /// A number that others can calculate with
    pub fn f32(&mut self) -> Result<f32, Broken> {
        let number = f32::from_le_bytes(self.array()?);
        match number.is_finite() {
            true => Ok(number),
            false => Err(Broken("not a number")),
        }
    }

    /// A number that needs less space if it is small
    pub fn small(&mut self) -> Result<u32, Broken> {
        let mut number = 0_u32;
        for shift in (0..28).step_by(7) {
            let byte = self.u8()?;
            number |= u32::from(byte & 127) << shift;
            if byte < 128 {
                return Ok(number);
            }
        }
        Err(Broken("the number is too large"))
    }

    /// Text that isn't longer than `most` bytes
    pub fn text(&mut self, most: usize) -> Result<String, Broken> {
        let count = self.small()? as usize;
        if count > most {
            return Err(Broken("the text is too long"));
        }
        let bytes = self.take(count)?;
        let text = std::str::from_utf8(bytes).map_err(|_| Broken("not text"))?;
        Ok(text.to_owned())
    }
}

/// The other direction
pub trait Put {
    fn put(&mut self, data: &[u8]);

    fn put_u8(&mut self, number: u8) {
        self.put(&[number]);
    }

    fn put_u16(&mut self, number: u16) {
        self.put(&number.to_le_bytes());
    }

    fn put_u32(&mut self, number: u32) {
        self.put(&number.to_le_bytes());
    }

    fn put_u64(&mut self, number: u64) {
        self.put(&number.to_le_bytes());
    }

    fn put_f32(&mut self, number: f32) {
        self.put(&number.to_le_bytes());
    }

    /// Only for those below 2^28
    fn put_small(&mut self, mut number: u32) {
        debug_assert!(number < 1 << 28);
        while number >= 128 {
            self.put_u8(number as u8 | 128);
            number >>= 7;
        }
        self.put_u8(number as u8);
    }

    fn put_text(&mut self, text: &str) {
        self.put_small(text.len() as u32);
        self.put(text.as_bytes());
    }
}

impl Put for Vec<u8> {
    fn put(&mut self, data: &[u8]) {
        self.extend_from_slice(data);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_and_back() {
        let mut data = Vec::new();
        for number in [0, 1, 127, 128, 300, (1 << 28) - 1] {
            data.put_small(number);
        }
        data.put_text("Grüße");
        data.put_f32(1.5);
        data.put_u64(u64::MAX);
        let mut reader = Reader::new(&data);
        for number in [0, 1, 127, 128, 300, (1 << 28) - 1] {
            assert_eq!(reader.small(), Ok(number));
        }
        assert_eq!(reader.text(10).as_deref(), Ok("Grüße"));
        assert_eq!(reader.f32(), Ok(1.5));
        assert_eq!(reader.u64(), Ok(u64::MAX));
        assert!(reader.is_empty() && reader.u8().is_err());
    }

    #[test]
    fn nothing_that_makes_no_sense() {
        assert!(Reader::new(&[255; 9]).small().is_err());
        assert!(Reader::new(&[3, b'a']).text(9).is_err());
        assert!(Reader::new(&[3, b'a', b'b', b'c']).text(2).is_err());
        assert!(Reader::new(&[2, 0xff, 0xff]).text(9).is_err());
        assert!(Reader::new(&f32::NAN.to_le_bytes()).f32().is_err());
    }
}
