//! Reading the headers of HTTP/2, which are compressed with HPACK (RFC 7541). What we write ourselves needs none of it.

use std::collections::VecDeque;

/// How large the table of headers that were there before can be. It is what counts if nobody says anything else.
const TABLE: usize = 4096;

/// More than this isn't what a daemon sends.
const LONGEST: usize = 64 * 1024;

/// The code that means the end. It is never in a text.
const END: usize = 256;

/// How many bits the code of each byte has. The codes follow from that: they are in the order of their length, and
/// then of the byte.
#[rustfmt::skip]
static LENGTHS: [u8; 257] = [
    13, 23, 28, 28, 28, 28, 28, 28, 28, 24, 30, 28, 28, 30, 28, 28, 28, 28, 28, 28,
    28, 28, 30, 28, 28, 28, 28, 28, 28, 28, 28, 28, 6, 10, 10, 12, 13, 6, 8, 11,
    10, 10, 8, 11, 8, 6, 6, 6, 5, 5, 5, 6, 6, 6, 6, 6, 6, 6, 7, 8,
    15, 6, 12, 10, 13, 6, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7,
    7, 7, 7, 7, 7, 7, 7, 7, 8, 7, 8, 13, 19, 13, 14, 6, 15, 5, 6, 5,
    6, 5, 6, 6, 6, 5, 7, 7, 6, 6, 6, 5, 6, 7, 6, 5, 5, 6, 7, 7,
    7, 7, 7, 15, 11, 14, 13, 28, 20, 22, 20, 20, 22, 22, 22, 23, 22, 23, 23, 23,
    23, 23, 24, 23, 24, 24, 22, 23, 24, 23, 23, 23, 23, 21, 22, 23, 22, 23, 23, 24,
    22, 21, 20, 22, 22, 23, 23, 21, 23, 22, 22, 24, 21, 22, 23, 23, 21, 21, 22, 21,
    23, 22, 23, 23, 20, 22, 22, 22, 23, 22, 22, 23, 26, 26, 20, 19, 22, 23, 22, 25,
    26, 26, 26, 27, 27, 26, 24, 25, 19, 21, 26, 27, 27, 26, 27, 24, 21, 21, 26, 26,
    28, 27, 27, 27, 20, 24, 20, 21, 22, 21, 21, 23, 22, 22, 25, 25, 24, 24, 26, 23,
    26, 27, 26, 26, 27, 27, 27, 27, 27, 28, 27, 27, 27, 27, 27, 26, 30,
];

/// The headers that everyone knows, from 1 on
#[rustfmt::skip]
static KNOWN: [(&str, &str); 61] = [
    (":authority", ""),
    (":method", "GET"),
    (":method", "POST"),
    (":path", "/"),
    (":path", "/index.html"),
    (":scheme", "http"),
    (":scheme", "https"),
    (":status", "200"),
    (":status", "204"),
    (":status", "206"),
    (":status", "304"),
    (":status", "400"),
    (":status", "404"),
    (":status", "500"),
    ("accept-charset", ""),
    ("accept-encoding", "gzip, deflate"),
    ("accept-language", ""),
    ("accept-ranges", ""),
    ("accept", ""),
    ("access-control-allow-origin", ""),
    ("age", ""),
    ("allow", ""),
    ("authorization", ""),
    ("cache-control", ""),
    ("content-disposition", ""),
    ("content-encoding", ""),
    ("content-language", ""),
    ("content-length", ""),
    ("content-location", ""),
    ("content-range", ""),
    ("content-type", ""),
    ("cookie", ""),
    ("date", ""),
    ("etag", ""),
    ("expect", ""),
    ("expires", ""),
    ("from", ""),
    ("host", ""),
    ("if-match", ""),
    ("if-modified-since", ""),
    ("if-none-match", ""),
    ("if-range", ""),
    ("if-unmodified-since", ""),
    ("last-modified", ""),
    ("link", ""),
    ("location", ""),
    ("max-forwards", ""),
    ("proxy-authenticate", ""),
    ("proxy-authorization", ""),
    ("range", ""),
    ("referer", ""),
    ("refresh", ""),
    ("retry-after", ""),
    ("server", ""),
    ("set-cookie", ""),
    ("strict-transport-security", ""),
    ("transfer-encoding", ""),
    ("user-agent", ""),
    ("vary", ""),
    ("via", ""),
    ("www-authenticate", ""),
];

pub type Header = (Vec<u8>, Vec<u8>);

/// What is in the headers makes no sense, so nothing after it can be read either.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Broken;

#[derive(Default)]
pub struct Decoder {
    /// The last one first
    before: VecDeque<Header>,
    size: usize,
    /// Less than what there could be, if the other side wants that
    most: Option<usize>,
}

impl Decoder {
    pub fn read(&mut self, mut data: &[u8]) -> Result<Vec<Header>, Broken> {
        let mut all = Vec::new();
        while let Some(first) = data.first().copied() {
            if first & 0x80 != 0 {
                let index = number(&mut data, 7)?;
                all.push(self.find(index)?);
            } else if first & 0xe0 == 0x20 {
                let most = number(&mut data, 5)?;
                if most > TABLE {
                    return Err(Broken);
                }
                self.most = Some(most);
                self.shrink(most);
            } else {
                let is_kept = first & 0x40 != 0;
                let index = number(&mut data, if is_kept { 6 } else { 4 })?;
                let name = match index {
                    0 => string(&mut data)?,
                    index => self.find(index)?.0,
                };
                let header = (name, string(&mut data)?);
                if is_kept {
                    self.keep(header.clone());
                }
                all.push(header);
            }
        }
        Ok(all)
    }

    fn find(&self, index: usize) -> Result<Header, Broken> {
        let index = index.checked_sub(1).ok_or(Broken)?;
        if let Some((name, value)) = KNOWN.get(index) {
            return Ok((name.as_bytes().to_vec(), value.as_bytes().to_vec()));
        }
        self.before.get(index - KNOWN.len()).cloned().ok_or(Broken)
    }

    fn keep(&mut self, header: Header) {
        let most = self.most.unwrap_or(TABLE);
        let size = size_of(&header);
        // One that is too large leaves an empty table.
        self.shrink(most.saturating_sub(size));
        if size <= most {
            self.size += size;
            self.before.push_front(header);
        }
    }

    fn shrink(&mut self, most: usize) {
        while self.size > most {
            let Some(old) = self.before.pop_back() else {
                return;
            };
            self.size -= size_of(&old);
        }
    }
}

/// As the RFC counts it
fn size_of((name, value): &Header) -> usize {
    name.len() + value.len() + 32
}

fn next(data: &mut &[u8]) -> Result<u8, Broken> {
    let all = *data;
    let (first, rest) = all.split_first().ok_or(Broken)?;
    *data = rest;
    Ok(*first)
}

/// A number that begins in the last bits of a byte
fn number(data: &mut &[u8], bits: u32) -> Result<usize, Broken> {
    let most = (1usize << bits) - 1;
    let mut value = usize::from(next(data)?) & most;
    if value < most {
        return Ok(value);
    }
    for shift in [0, 7, 14, 21] {
        let byte = usize::from(next(data)?);
        value += (byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Ok(value);
        }
    }
    Err(Broken)
}

fn string(data: &mut &[u8]) -> Result<Vec<u8>, Broken> {
    let is_packed = data.first().ok_or(Broken)? & 0x80 != 0;
    let length = number(data, 7)?;
    if length > data.len() || length > LONGEST {
        return Err(Broken);
    }
    let all = *data;
    let (text, rest) = all.split_at(length);
    *data = rest;
    match is_packed {
        true => unpack(text),
        false => Ok(text.to_vec()),
    }
}

/// All bytes in the order of their codes, and the first code of each length with its place there
struct Codes {
    order: Vec<usize>,
    /// The first code, how many there are, and where they begin in `order`, for each length
    lengths: [(u32, u32, usize); 31],
}

impl Codes {
    fn new() -> Self {
        let mut order: Vec<usize> = (0..LENGTHS.len()).collect();
        order.sort_by_key(|i| (LENGTHS[*i], *i));
        let mut lengths = [(0, 0, 0); 31];
        let (mut code, mut at) = (0u32, 0);
        for (length, entry) in lengths.iter_mut().enumerate().skip(1) {
            code <<= 1;
            let count = LENGTHS
                .iter()
                .filter(|l| usize::from(**l) == length)
                .count();
            *entry = (code, count as u32, at);
            code += count as u32;
            at += count;
        }
        Self { order, lengths }
    }
}

fn unpack(text: &[u8]) -> Result<Vec<u8>, Broken> {
    static CODES: std::sync::LazyLock<Codes> = std::sync::LazyLock::new(Codes::new);
    let mut all = Vec::with_capacity(text.len() * 2);
    let (mut code, mut length) = (0u32, 0usize);
    let bits = text
        .iter()
        .flat_map(|byte| (0..8).rev().map(move |i| (byte >> i) & 1));
    for bit in bits {
        code = (code << 1) | u32::from(bit);
        length += 1;
        let Some((first, count, at)) = CODES.lengths.get(length).copied() else {
            return Err(Broken);
        };
        if code >= first && code - first < count {
            let byte = CODES.order[at + (code - first) as usize];
            if byte == END {
                return Err(Broken);
            }
            all.push(byte as u8);
            (code, length) = (0, 0);
        }
    }
    // The rest of the last byte is the start of the code for the end, which only has ones.
    let is_rest = length < 8 && code == (1 << length) - 1;
    is_rest.then_some(all).ok_or(Broken)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(hex: &str) -> Vec<u8> {
        let digits: Vec<u8> = hex.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
        let digits = digits.chunks(2).map(|c| std::str::from_utf8(c).unwrap());
        digits.map(|d| u8::from_str_radix(d, 16).unwrap()).collect()
    }

    fn read(decoder: &mut Decoder, hex: &str) -> String {
        let text = |b: Vec<u8>| String::from_utf8(b).unwrap();
        let all = decoder.read(&bytes(hex)).unwrap().into_iter();
        let all: Vec<_> = all
            .map(|(n, v)| format!("{}={}", text(n), text(v)))
            .collect();
        all.join(" ")
    }

    /// The examples of the RFC, in C.4
    #[test]
    fn requests_after_each_other() {
        let mut decoder = Decoder::default();
        assert_eq!(
            read(&mut decoder, "8286 8441 8cf1 e3c2 e5f2 3a6b a0ab 90f4 ff"),
            ":method=GET :scheme=http :path=/ :authority=www.example.com"
        );
        assert_eq!(decoder.size, 57);
        assert_eq!(
            read(&mut decoder, "8286 84be 5886 a8eb 1064 9cbf"),
            ":method=GET :scheme=http :path=/ :authority=www.example.com cache-control=no-cache"
        );
        assert_eq!(
            read(
                &mut decoder,
                "8287 85bf 4088 25a8 49e9 5ba9 7d7f 8925 a849 e95b b8e8 b4bf"
            ),
            ":method=GET :scheme=https :path=/index.html :authority=www.example.com custom-key=custom-value"
        );
        assert_eq!(decoder.size, 164);
    }

    /// C.2.2 and C.2.3
    #[test]
    fn without_a_table() {
        let mut decoder = Decoder::default();
        let hex = "040c 2f73 616d 706c 652f 7061 7468";
        assert_eq!(read(&mut decoder, hex), ":path=/sample/path");
        let hex = "1008 7061 7373 776f 7264 0673 6563 7265 74";
        assert_eq!(read(&mut decoder, hex), "password=secret");
        assert!(decoder.before.is_empty());
    }

    #[test]
    fn what_makes_no_sense() {
        for hex in [
            "80",
            "ff",
            "be",
            "41",
            "4005 61",
            "3fff ffff ffff",
            "0484 ffff ffff",
        ] {
            let mut decoder = Decoder::default();
            assert_eq!(decoder.read(&bytes(hex)), Err(Broken), "{hex}");
        }
    }

    #[test]
    fn a_smaller_table() {
        let mut decoder = Decoder::default();
        read(&mut decoder, "8286 8441 8cf1 e3c2 e5f2 3a6b a0ab 90f4 ff");
        assert_eq!(read(&mut decoder, "20"), "");
        assert!(decoder.before.is_empty() && decoder.size == 0);
        assert_eq!(decoder.read(&bytes("be")), Err(Broken));
    }
}
