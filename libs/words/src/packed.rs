//! The lists of `wordfreq`, a package for Python: how common words are, as MessagePack in gzip. It is an array: what it is, and then
//! a list of words for each hundredth of a bel, beginning with those that would be all there is.

use std::io::Read;

/// None of them has this much in it.
const MOST: u64 = 64 << 20;

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let (part, rest) = self.0.split_at_checked(count)?;
        self.0 = rest;
        Some(part)
    }

    fn number(&mut self, bytes: usize) -> Option<usize> {
        let bytes = self.take(bytes)?;
        Some(bytes.iter().fold(0, |n, b| n << 8 | usize::from(*b)))
    }

    fn list(&mut self) -> Option<usize> {
        match self.number(1)? {
            n @ 0x90..=0x9f => Some(n & 0x0f),
            0xdc => self.number(2),
            0xdd => self.number(4),
            _ => None,
        }
    }

    fn text(&mut self) -> Option<&'a str> {
        let length = match self.number(1)? {
            n @ 0xa0..=0xbf => n & 0x1f,
            0xd9 => self.number(1)?,
            0xda => self.number(2)?,
            0xdb => self.number(4)?,
            _ => return None,
        };
        std::str::from_utf8(self.take(length)?).ok()
    }
}

/// A line with each word and how often it is there in a billion, as [`crate::Words::new`] wants it. `None` if it is something else.
pub fn unpack(file: &[u8]) -> Option<String> {
    let mut data = Vec::new();
    let mut unzipped = flate2::read::GzDecoder::new(file).take(MOST);
    unzipped.read_to_end(&mut data).ok()?;
    let mut reader = Reader(&data);
    let count = reader.list()?;
    // `{"format": "cB", "version": 1}`
    let is_known = reader.number(1)? == 0x82
        && reader.text()? == "format"
        && reader.text()? == "cB"
        && reader.text()? == "version"
        && reader.number(1)? == 1;
    if !is_known {
        return None;
    }
    let mut lines = String::new();
    for hundredth in 0..count.saturating_sub(1) {
        let often = 10f64.powf(9.0 - hundredth as f64 / 100.0).round();
        for _ in 0..reader.list()? {
            let word = reader.text()?;
            // All numbers are the same one there.
            if !word.contains(char::is_numeric) {
                lines.push_str(&format!("{word} {often}\n"));
            }
        }
    }
    Some(lines)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn packed(data: &[u8]) -> Vec<u8> {
        let mut file = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        file.write_all(data).unwrap();
        file.finish().unwrap()
    }

    #[test]
    fn words_of_a_list() {
        let data =
            b"\x94\x82\xa6format\xa2cB\xa7version\x01\x90\x92\xa3the\xd9\x02of\x92\xa400:0\xa1a";
        let lines = unpack(&packed(data)).unwrap();
        assert_eq!(lines, "the 977237221\nof 977237221\na 954992586\n");
        // Neither half of one, nor something else
        assert_eq!(unpack(&packed(&data[..30])), None);
        assert_eq!(unpack(&packed(b"\x91\x81\xa1a\x01")), None);
        assert_eq!(unpack(b"the 12"), None);
    }
}
