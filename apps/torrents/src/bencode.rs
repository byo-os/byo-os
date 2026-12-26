//! Bencode, which `.torrent` files are in. They come from anywhere, so nothing in them is trusted.

/// How deep lists can be in each other. Real ones hardly need more than ten levels.
const DEPTH: usize = 64;

/// More values than that don't make sense, but would need a lot of memory.
const MOST: usize = 2_000_000;

#[derive(Debug, PartialEq)]
pub enum Value<'a> {
    Int(i64),
    Bytes(&'a [u8]),
    List(Vec<Self>),
    Dict(Vec<(&'a [u8], Self)>),
}

impl<'a> Value<'a> {
    pub fn get(&self, key: &str) -> Option<&Self> {
        let Self::Dict(all) = self else {
            return None;
        };
        all.iter()
            .find(|(k, _)| *k == key.as_bytes())
            .map(|(_, v)| v)
    }

    pub fn number(&self) -> Option<u64> {
        match self {
            Self::Int(n) => u64::try_from(*n).ok(),
            _ => None,
        }
    }

    pub fn text(&self) -> Option<&'a str> {
        match self {
            Self::Bytes(bytes) => std::str::from_utf8(bytes).ok(),
            _ => None,
        }
    }

    pub fn list(&self) -> &[Self] {
        match self {
            Self::List(all) => all,
            _ => &[],
        }
    }
}

struct Reader<'a> {
    rest: &'a [u8],
    count: usize,
}

/// `None` if it isn't valid, or there is something after it.
pub fn read(data: &[u8]) -> Option<Value<'_>> {
    let mut reader = Reader {
        rest: data,
        count: 0,
    };
    let value = reader.value(0)?;
    // Some programs end the file with a new line.
    reader.rest.trim_ascii().is_empty().then_some(value)
}

impl<'a> Reader<'a> {
    fn value(&mut self, depth: usize) -> Option<Value<'a>> {
        self.count += 1;
        if depth > DEPTH || self.count > MOST {
            return None;
        }
        match self.rest.first()? {
            b'i' => {
                self.skip();
                let number = self.until(b'e')?;
                Some(Value::Int(number.parse().ok()?))
            }
            b'l' => {
                self.skip();
                let mut all = Vec::new();
                while !self.ends()? {
                    all.push(self.value(depth + 1)?);
                }
                Some(Value::List(all))
            }
            b'd' => {
                self.skip();
                let mut all = Vec::new();
                while !self.ends()? {
                    let key = self.bytes()?;
                    all.push((key, self.value(depth + 1)?));
                }
                Some(Value::Dict(all))
            }
            _ => self.bytes().map(Value::Bytes),
        }
    }

    fn skip(&mut self) {
        self.rest = &self.rest[1..];
    }

    /// Whether a list ends here
    fn ends(&mut self) -> Option<bool> {
        let is_end = *self.rest.first()? == b'e';
        if is_end {
            self.skip();
        }
        Some(is_end)
    }

    fn until(&mut self, end: u8) -> Option<&'a str> {
        // A number isn't longer than that.
        let at = self.rest.iter().take(24).position(|b| *b == end)?;
        let (text, rest) = self.rest.split_at(at);
        self.rest = &rest[1..];
        std::str::from_utf8(text).ok()
    }

    fn bytes(&mut self) -> Option<&'a [u8]> {
        self.rest.first().filter(|b| b.is_ascii_digit())?;
        let length: usize = self.until(b':')?.parse().ok()?;
        let (bytes, rest) = self.rest.split_at_checked(length)?;
        self.rest = rest;
        Some(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values() {
        let value = read(b"d3:cow3:moo4:listli-3e0:ee").unwrap();
        assert_eq!(value.get("cow").unwrap().text(), Some("moo"));
        let list = value.get("list").unwrap().list();
        assert_eq!(list, [Value::Int(-3), Value::Bytes(b"")]);
        assert_eq!(value.get("dog"), None);
        assert_eq!(read(b"i42e\n").unwrap().number(), Some(42));
        assert_eq!(read(b"i-1e").unwrap().number(), None);
    }

    #[test]
    fn nonsense() {
        for data in [
            "",
            "i",
            "ie",
            "i1",
            "l",
            "li1e",
            "d1:ae",
            "di1ei2ee",
            "5:abc",
            "-1:a",
            "i1ei2e",
            "99999999999999999999:a",
            "x",
        ] {
            assert_eq!(read(data.as_bytes()), None, "{data}");
        }
        assert_eq!(read(&vec![b'l'; 1_000_000]), None);
    }
}
