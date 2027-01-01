//! As much of PDF as it takes to add something to a document, to take pages out of it, and to put them on others.
//!
//! What is written is always a new file with only what can still be reached. So nothing of what was replaced stays in it,
//! as it would if changes were only added to the end.

use byo_kit::tr;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{Read as _, Write as _};

/// How deep things can be in each other
const DEPTH: usize = 64;

/// The largest part of a file that is unpacked
const MOST: u64 = 512 * 1024 * 1024;
const MOST_PAGES: usize = 100_000;

#[derive(Debug, Clone, PartialEq)]
pub enum Object {
    Null,
    Bool(bool),
    Int(i64),
    Real(f64),
    Text(Vec<u8>),
    Name(String),
    Array(Vec<Object>),
    Dict(Dict),
    Stream(Dict, Data),
    /// Another object, by its number
    Ref(u32),
}

/// What is in a stream, packed as its dictionary says
#[derive(Debug, Clone, PartialEq)]
pub enum Data {
    /// From one byte of the file to another
    InFile(usize, usize),
    Own(Vec<u8>),
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Dict(Vec<(String, Object)>);

impl Dict {
    pub fn new<const N: usize>(entries: [(&str, Object); N]) -> Self {
        Self(entries.map(|(k, v)| (k.to_owned(), v)).into())
    }

    pub fn get(&self, key: &str) -> Option<&Object> {
        self.0.iter().find(|(k, _)| k == key).map(|e| &e.1)
    }

    pub fn set(&mut self, key: &str, value: Object) {
        match self.0.iter_mut().find(|(k, _)| k == key) {
            Some(entry) => entry.1 = value,
            None => self.0.push((key.to_owned(), value)),
        }
    }

    pub fn remove(&mut self, key: &str) {
        self.0.retain(|(k, _)| k != key);
    }
}

impl Object {
    pub fn name(name: &str) -> Self {
        Self::Name(name.to_owned())
    }

    pub fn numbers(numbers: &[f64]) -> Self {
        Self::Array(numbers.iter().map(|n| Self::Real(*n)).collect())
    }

    /// Text for people, in any script
    pub fn text(text: &str) -> Self {
        if text.is_ascii() {
            return Self::Text(text.as_bytes().to_vec());
        }
        let units = text.encode_utf16().flat_map(u16::to_be_bytes);
        Self::Text([0xfe, 0xff].into_iter().chain(units).collect())
    }

    pub fn number(&self) -> Option<f64> {
        match self {
            Self::Int(n) => Some(*n as f64),
            Self::Real(n) => Some(*n),
            _ => None,
        }
    }

    fn int(&self) -> Option<i64> {
        match self {
            Self::Int(n) => Some(*n),
            _ => None,
        }
    }

    pub fn dict(&self) -> Option<&Dict> {
        match self {
            Self::Dict(dict) | Self::Stream(dict, _) => Some(dict),
            _ => None,
        }
    }

    pub fn is_name(&self, name: &str) -> bool {
        matches!(self, Self::Name(n) if n == name)
    }
}

// -- Reading -----------------------------------------------------------------------

struct Parser<'a> {
    data: &'a [u8],
    at: usize,
}

fn is_space(byte: u8) -> bool {
    matches!(byte, 0 | 9 | 10 | 12 | 13 | 32)
}

fn is_delimiter(byte: u8) -> bool {
    b"()<>[]{}/%".contains(&byte)
}

impl<'a> Parser<'a> {
    fn new(data: &'a [u8], at: usize) -> Self {
        Self { data, at }
    }

    fn peek(&self) -> Option<u8> {
        self.data.get(self.at).copied()
    }

    fn skip_space(&mut self) {
        while let Some(byte) = self.peek() {
            if byte == b'%' {
                while self.peek().is_some_and(|b| b != b'\n' && b != b'\r') {
                    self.at += 1;
                }
            } else if is_space(byte) {
                self.at += 1;
            } else {
                break;
            }
        }
    }

    /// Something without spaces, such as a number or `obj`
    fn word(&mut self) -> &'a [u8] {
        self.skip_space();
        let start = self.at;
        while self
            .peek()
            .is_some_and(|b| !is_space(b) && !is_delimiter(b))
        {
            self.at += 1;
        }
        &self.data[start..self.at]
    }

    fn takes(&mut self, word: &[u8]) -> bool {
        let start = self.at;
        if self.word() == word {
            return true;
        }
        self.at = start;
        false
    }

    fn unsigned(&mut self) -> Option<u64> {
        let start = self.at;
        let number = std::str::from_utf8(self.word())
            .ok()
            .and_then(|w| w.parse().ok());
        if number.is_none() {
            self.at = start;
        }
        number
    }

    fn object(&mut self, depth: usize) -> Option<Object> {
        if depth > DEPTH {
            return None;
        }
        self.skip_space();
        let rest = &self.data[self.at.min(self.data.len())..];
        match rest {
            [b'<', b'<', ..] => {
                self.at += 2;
                self.dict(depth).map(Object::Dict)
            }
            [b'<', ..] => self.hex(),
            [b'(', ..] => self.text(),
            [b'/', ..] => self.name().map(Object::Name),
            [b'[', ..] => {
                self.at += 1;
                let mut all = Vec::new();
                loop {
                    self.skip_space();
                    if self.peek()? == b']' {
                        self.at += 1;
                        return Some(Object::Array(all));
                    }
                    all.push(self.object(depth + 1)?);
                }
            }
            _ => self.other(),
        }
    }

    fn other(&mut self) -> Option<Object> {
        let start = self.at;
        // `12 0 R`
        if let Some(number) = self.unsigned() {
            if self.unsigned().is_some() && self.takes(b"R") {
                return Some(Object::Ref(u32::try_from(number).ok()?));
            }
            self.at = start;
        }
        let word = std::str::from_utf8(self.word()).ok()?;
        match word {
            "" => None,
            "null" => Some(Object::Null),
            "true" => Some(Object::Bool(true)),
            "false" => Some(Object::Bool(false)),
            _ => {
                if let Ok(number) = word.parse::<i64>() {
                    return Some(Object::Int(number));
                }
                let is_number = word
                    .bytes()
                    .all(|b| b.is_ascii_digit() || b"+-.".contains(&b));
                // Some programs write `--5` and the like.
                let number = word.trim_start_matches('-').parse::<f64>();
                let sign = if word.starts_with('-') { -1.0 } else { 1.0 };
                is_number.then(|| Object::Real(number.unwrap_or(0.0) * sign))
            }
        }
    }

    /// After the `<<`
    fn dict(&mut self, depth: usize) -> Option<Dict> {
        let mut entries = Vec::new();
        loop {
            self.skip_space();
            match self.peek()? {
                b'>' => {
                    self.at += 2;
                    return Some(Dict(entries));
                }
                b'/' => {
                    let key = self.name()?;
                    entries.push((key, self.object(depth + 1)?));
                }
                _ => return None,
            }
        }
    }

    fn name(&mut self) -> Option<String> {
        self.at += 1;
        let start = self.at;
        while self
            .peek()
            .is_some_and(|b| !is_space(b) && !is_delimiter(b))
        {
            self.at += 1;
        }
        let raw = &self.data[start..self.at];
        // Bytes that aren't ASCII are kept as characters with the same number.
        let mut name = String::new();
        let mut i = 0;
        while i < raw.len() {
            let code = raw.get(i + 1..i + 3).filter(|_| raw[i] == b'#');
            let code = code.and_then(|c| std::str::from_utf8(c).ok());
            match code.and_then(|c| u8::from_str_radix(c, 16).ok()) {
                Some(byte) => {
                    name.push(char::from(byte));
                    i += 3;
                }
                None => {
                    name.push(char::from(raw[i]));
                    i += 1;
                }
            }
        }
        Some(name)
    }

    fn hex(&mut self) -> Option<Object> {
        self.at += 1;
        let mut digits = Vec::new();
        loop {
            let byte = self.peek()?;
            self.at += 1;
            match char::from(byte).to_digit(16) {
                Some(digit) => digits.push(digit as u8),
                None if byte == b'>' => break,
                None => {}
            }
        }
        let bytes = digits
            .chunks(2)
            .map(|d| d[0] * 16 + d.get(1).copied().unwrap_or(0));
        Some(Object::Text(bytes.collect()))
    }

    fn text(&mut self) -> Option<Object> {
        self.at += 1;
        let mut text = Vec::new();
        let mut open = 1;
        loop {
            let byte = self.peek()?;
            self.at += 1;
            match byte {
                b'(' => open += 1,
                b')' => {
                    open -= 1;
                    if open == 0 {
                        return Some(Object::Text(text));
                    }
                }
                b'\\' => {
                    let next = self.peek()?;
                    self.at += 1;
                    match next {
                        b'n' => text.push(b'\n'),
                        b'r' => text.push(b'\r'),
                        b't' => text.push(b'\t'),
                        b'b' => text.push(8),
                        b'f' => text.push(12),
                        b'0'..=b'7' => {
                            let mut code = u32::from(next - b'0');
                            for _ in 0..2 {
                                let Some(digit @ b'0'..=b'7') = self.peek() else {
                                    break;
                                };
                                code = code * 8 + u32::from(digit - b'0');
                                self.at += 1;
                            }
                            text.push(code as u8);
                        }
                        // The line goes on.
                        b'\r' => {
                            if self.peek() == Some(b'\n') {
                                self.at += 1;
                            }
                        }
                        b'\n' => {}
                        other => text.push(other),
                    }
                    continue;
                }
                _ => {}
            }
            text.push(byte);
        }
    }
}

/// Where an object is in a file
#[derive(Debug, Clone, Copy, PartialEq)]
enum Place {
    At(usize),
    /// In a stream with several, and which one it is there
    In(u32, usize),
}

/// What is said about a page, also by those that it is in
#[derive(Debug, Clone)]
pub struct Sheet {
    pub number: u32,
    /// What one sees of it: left, bottom, right and top, in points
    pub area: [f64; 4],
    /// To the right, in degrees
    pub angle: i32,
    resources: Object,
}

impl Sheet {
    /// Width and height as one sees it, in points
    pub fn size(&self) -> (f64, f64) {
        let [left, bottom, right, top] = self.area;
        match self.angle % 180 {
            0 => (right - left, top - bottom),
            _ => (top - bottom, right - left),
        }
    }

    /// Where a point is that is `x` to the right of and `y` below the corner at the top left, as one sees it, in points:
    /// x' = a x + c y + e and y' = b x + d y + f.
    pub fn to_page(&self) -> [f64; 6] {
        let [left, bottom, right, top] = self.area;
        match self.angle {
            90 => [0.0, 1.0, 1.0, 0.0, left, bottom],
            180 => [-1.0, 0.0, 0.0, 1.0, right, bottom],
            270 => [0.0, -1.0, -1.0, 0.0, right, top],
            _ => [1.0, 0.0, 0.0, -1.0, left, top],
        }
    }
}

pub fn apply(m: [f64; 6], (x, y): (f64, f64)) -> (f64, f64) {
    (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5])
}

pub struct Document {
    data: Vec<u8>,
    places: HashMap<u32, Place>,
    /// Objects that are new, or others than in the file
    changed: HashMap<u32, Object>,
    trailer: Dict,
    next: u32,
    /// Streams with several objects that were read already
    packs: std::cell::RefCell<HashMap<u32, std::rc::Rc<Vec<(u32, Object)>>>>,
}

fn find(data: &[u8], what: &[u8], from: usize) -> Option<usize> {
    let rest = data.get(from..)?;
    rest.windows(what.len())
        .position(|w| w == what)
        .map(|i| i + from)
}

impl Document {
    /// One without anything in it
    pub fn empty() -> Self {
        Self {
            data: Vec::new(),
            places: HashMap::new(),
            changed: HashMap::new(),
            trailer: Dict::default(),
            next: 1,
            packs: Default::default(),
        }
    }

    pub fn read(data: Vec<u8>) -> Result<Self, String> {
        let mut document = Self {
            data,
            ..Self::empty()
        };
        let is_good = document.read_table().is_some() && !document.sheets().is_empty();
        if !is_good {
            // Some files are damaged, or were put together by programs that count wrong.
            document.search();
        }
        if document.trailer.get("Encrypt").is_some() {
            return Err(tr!("This document is password-protected").into());
        }
        if document.sheets().is_empty() {
            return Err(tr!("This isn’t a valid PDF").into());
        }
        let last = document.places.keys().max().copied().unwrap_or(0);
        document.next = last.checked_add(1).ok_or(tr!("This isn’t a valid PDF"))?;
        Ok(document)
    }

    /// The table at the end that says where everything is
    fn read_table(&mut self) -> Option<()> {
        let tail = self.data.len().saturating_sub(2048);
        let start = self.data[tail..]
            .windows(9)
            .rposition(|w| w == b"startxref")?
            + tail;
        let mut next = Parser::new(&self.data, start + 9).unsigned();
        let mut seen = HashSet::new();
        while let Some(at) = next {
            let at = usize::try_from(at).ok()?;
            if at >= self.data.len() || !seen.insert(at) {
                break;
            }
            let (trailer, places) = self.read_part(at)?;
            for (number, place) in places {
                // The newest comes first.
                self.places.entry(number).or_insert(place);
            }
            for (key, value) in &trailer.0 {
                if self.trailer.get(key).is_none() {
                    self.trailer.set(key, value.clone());
                }
            }
            next = trailer.get("Prev").and_then(Object::int).map(|p| p as u64);
        }
        self.trailer.get("Root").map(|_| ())
    }

    fn read_part(&self, at: usize) -> Option<(Dict, Vec<(u32, Place)>)> {
        let mut parser = Parser::new(&self.data, at);
        if !parser.takes(b"xref") {
            let Object::Stream(dict, data) = self.object_at(at, None)? else {
                return None;
            };
            let places = self.read_packed_table(&dict, &data)?;
            return Some((dict, places));
        }
        let mut places = Vec::new();
        while !parser.takes(b"trailer") {
            let first = u32::try_from(parser.unsigned()?).ok()?;
            for i in 0..u32::try_from(parser.unsigned()?).ok()? {
                let place = parser.unsigned()?;
                parser.unsigned()?;
                if parser.word() == b"n" {
                    places.push((
                        first.checked_add(i)?,
                        Place::At(usize::try_from(place).ok()?),
                    ));
                }
            }
        }
        let Object::Dict(trailer) = parser.object(0)? else {
            return None;
        };
        // For programs that don't know the other kind of table, some objects are only listed there.
        if let Some(other) = trailer.get("XRefStm").and_then(Object::int)
            && let Some((_, more)) = self.read_part(usize::try_from(other).ok()?)
        {
            places.extend(more);
        }
        Some((trailer, places))
    }

    fn read_packed_table(&self, dict: &Dict, data: &Data) -> Option<Vec<(u32, Place)>> {
        let ints = |key: &str| match dict.get(key) {
            Some(Object::Array(all)) => all.iter().map(Object::int).collect::<Option<Vec<_>>>(),
            _ => None,
        };
        let widths = ints("W")?;
        let widths: Vec<usize> = widths
            .iter()
            .map(|w| usize::try_from(*w).ok().filter(|w| *w <= 8))
            .collect::<Option<_>>()?;
        let [kind, second, third] = widths[..] else {
            return None;
        };
        let parts = ints("Index").unwrap_or_else(|| {
            let size = dict.get("Size").and_then(Object::int).unwrap_or(0);
            vec![0, size]
        });
        let data = self.unpack(dict, data).ok()?;
        let mut rows = data.chunks_exact((kind + second + third).max(1));
        let number = |bytes: &[u8]| bytes.iter().fold(0_u64, |all, b| all << 8 | u64::from(*b));
        let mut places = Vec::new();
        for part in parts.chunks_exact(2) {
            for i in 0..part[1] {
                let Some(row) = rows.next() else {
                    return Some(places);
                };
                let what = if kind == 0 { 1 } else { number(&row[..kind]) };
                let a = number(&row[kind..kind + second]);
                let b = number(&row[kind + second..]);
                let id = u32::try_from(part[0].checked_add(i)?).ok()?;
                match what {
                    1 => places.push((id, Place::At(usize::try_from(a).ok()?))),
                    2 => places.push((id, Place::In(u32::try_from(a).ok()?, b as usize))),
                    _ => {}
                }
            }
        }
        Some(places)
    }

    /// Without a table that makes sense, look for everything that looks like an object.
    fn search(&mut self) {
        self.places.clear();
        self.packs.borrow_mut().clear();
        let mut trailer = Dict::default();
        let mut packs = Vec::new();
        let mut at = 0;
        while let Some(found) = find(&self.data, b"obj", at) {
            at = found + 3;
            if self.data[..found].ends_with(b"end") {
                continue;
            }
            // Back over `12 0 `
            let digits = |end: usize| {
                let space = self.data[..end].iter().rev().take_while(|b| is_space(**b));
                let end = end - space.count();
                let digits = self.data[..end].iter().rev();
                (end - digits.take_while(|b| b.is_ascii_digit()).count(), end)
            };
            let (middle, _) = digits(found);
            let (start, end) = digits(middle);
            let number = std::str::from_utf8(&self.data[start..end]).unwrap_or_default();
            let Ok(number) = number.parse::<u32>() else {
                continue;
            };
            self.places.insert(number, Place::At(start));
        }
        let numbers: Vec<u32> = self.places.keys().copied().collect();
        for number in numbers {
            let object = self.get(number);
            let Some(dict) = object.dict() else {
                continue;
            };
            let is = |name| dict.get("Type").is_some_and(|t| t.is_name(name));
            if is("ObjStm") {
                packs.push(number);
            } else if is("Catalog") {
                trailer.set("Root", Object::Ref(number));
            } else if is("XRef")
                && let Some(encrypt) = dict.get("Encrypt")
            {
                trailer.set("Encrypt", encrypt.clone());
            }
        }
        packs.sort_unstable();
        for pack in packs {
            for (i, (number, object)) in self.pack(pack).iter().enumerate() {
                self.places.entry(*number).or_insert(Place::In(pack, i));
                let kind = object.dict().and_then(|d| d.get("Type"));
                if kind.is_some_and(|t| t.is_name("Catalog")) {
                    trailer.set("Root", Object::Ref(*number));
                }
            }
        }
        let mut at = 0;
        while let Some(found) = find(&self.data, b"trailer", at) {
            at = found + 7;
            if let Some(Object::Dict(old)) = Parser::new(&self.data, at).object(0) {
                for key in ["Root", "Info", "Encrypt"] {
                    if let Some(value) = old.get(key) {
                        trailer.set(key, value.clone());
                    }
                }
            }
        }
        self.trailer = trailer;
    }

    /// `12 0 obj … endobj` in the file. `None` for any number
    fn object_at(&self, at: usize, number: Option<u32>) -> Option<Object> {
        let mut parser = Parser::new(&self.data, at);
        let found = parser.unsigned()?;
        parser.unsigned()?;
        if !parser.takes(b"obj") || number.is_some_and(|n| u64::from(n) != found) {
            return None;
        }
        let object = parser.object(0)?;
        let Object::Dict(dict) = object else {
            return Some(object);
        };
        if !parser.takes(b"stream") {
            return Some(Object::Dict(dict));
        }
        let mut start = parser.at;
        if self.data.get(start) == Some(&b'\r') {
            start += 1;
        }
        if self.data.get(start) == Some(&b'\n') {
            start += 1;
        }
        let length = match dict.get("Length") {
            Some(Object::Ref(other)) if Some(*other) != number => self.get(*other).int(),
            Some(length) => length.int(),
            None => None,
        };
        let end = length.and_then(|l| start.checked_add(usize::try_from(l).ok()?));
        let is_end = |end: &usize| {
            *end <= self.data.len() && Parser::new(&self.data, *end).takes(b"endstream")
        };
        let end = match end.filter(is_end) {
            Some(end) => end,
            // The length is wrong.
            None => {
                let end = find(&self.data, b"endstream", start)?;
                let line = &self.data[start..end];
                let cut = if line.ends_with(b"\r\n") {
                    2
                } else {
                    usize::from(line.ends_with(b"\n") || line.ends_with(b"\r"))
                };
                end - cut
            }
        };
        Some(Object::Stream(dict, Data::InFile(start, end)))
    }

    /// The objects in a stream that has several
    fn pack(&self, number: u32) -> std::rc::Rc<Vec<(u32, Object)>> {
        if let Some(pack) = self.packs.borrow().get(&number) {
            return pack.clone();
        }
        // If it is in itself, it is empty.
        self.packs.borrow_mut().insert(number, Default::default());
        let read = || {
            let Some(Place::At(at)) = self.places.get(&number) else {
                return None;
            };
            let Object::Stream(dict, data) = self.object_at(*at, Some(number))? else {
                return None;
            };
            let int = |key| dict.get(key).map(|o| self.resolve(o)).and_then(|o| o.int());
            let first = usize::try_from(int("First")?).ok()?;
            let data = self.unpack(&dict, &data).ok()?;
            let mut header = Parser::new(&data, 0);
            let mut all = Vec::new();
            for _ in 0..int("N")? {
                let number = u32::try_from(header.unsigned()?).ok()?;
                let at = usize::try_from(header.unsigned()?).ok()?;
                let object = Parser::new(&data, first.checked_add(at)?).object(0);
                all.push((number, object.unwrap_or(Object::Null)));
            }
            Some(all)
        };
        let pack = std::rc::Rc::new(read().unwrap_or_default());
        self.packs.borrow_mut().insert(number, pack.clone());
        pack
    }

    pub fn get(&self, number: u32) -> Object {
        if let Some(object) = self.changed.get(&number) {
            return object.clone();
        }
        let found = match self.places.get(&number) {
            Some(Place::At(at)) => self.object_at(*at, Some(number)),
            Some(Place::In(pack, i)) => {
                let pack = self.pack(*pack);
                let same = pack.get(*i).filter(|(n, _)| *n == number);
                let found = same.or_else(|| pack.iter().find(|(n, _)| *n == number));
                found.map(|(_, object)| object.clone())
            }
            None => None,
        };
        found.unwrap_or(Object::Null)
    }

    /// What an object says, even if that is only which other object to look at
    pub fn resolve(&self, object: &Object) -> Object {
        let mut object = object.clone();
        for _ in 0..16 {
            match object {
                Object::Ref(number) => object = self.get(number),
                object => return object,
            }
        }
        Object::Null
    }

    pub fn entry(&self, dict: &Dict, key: &str) -> Option<Object> {
        let value = self.resolve(dict.get(key)?);
        (value != Object::Null).then_some(value)
    }

    /// So many numbers in a list
    pub fn numbers<const N: usize>(&self, dict: &Dict, key: &str) -> Option<[f64; N]> {
        let Some(Object::Array(all)) = self.entry(dict, key) else {
            return None;
        };
        let numbers: Option<Vec<f64>> = all.iter().map(|n| self.resolve(n).number()).collect();
        numbers?.try_into().ok()
    }

    pub fn change(&mut self, number: u32, object: Object) {
        self.changed.insert(number, object);
    }

    pub fn add(&mut self, object: Object) -> u32 {
        let number = self.next;
        self.next += 1;
        self.changed.insert(number, object);
        number
    }

    /// Something that is packed if that makes it smaller
    pub fn add_stream(&mut self, mut dict: Dict, data: Vec<u8>) -> u32 {
        let level = flate2::Compression::default();
        let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), level);
        let is_written = encoder.write_all(&data).is_ok();
        let packed = encoder.finish().unwrap_or_default();
        let is_packed = is_written && !packed.is_empty();
        let data = if is_packed && packed.len() < data.len() {
            dict.set("Filter", Object::name("FlateDecode"));
            packed
        } else {
            data
        };
        self.add(Object::Stream(dict, Data::Own(data)))
    }

    fn bytes<'a>(&'a self, data: &'a Data) -> &'a [u8] {
        match data {
            Data::InFile(start, end) => self.data.get(*start..*end).unwrap_or_default(),
            Data::Own(data) => data,
        }
    }

    /// What is in a stream. Only the usual way to pack it is known.
    pub fn unpack(&self, dict: &Dict, data: &Data) -> Result<Vec<u8>, String> {
        let list = |key: &str| match self.entry(dict, key) {
            Some(Object::Array(all)) => all.iter().map(|o| self.resolve(o)).collect(),
            Some(one) => vec![one],
            None => Vec::new(),
        };
        let filters = list("Filter");
        let settings = list("DecodeParms");
        let mut data = self.bytes(data).to_vec();
        for (i, filter) in filters.iter().enumerate() {
            if !filter.is_name("FlateDecode") && !filter.is_name("Fl") {
                return Err(tr!("This document uses a feature that isn’t supported").into());
            }
            let mut unpacked = Vec::new();
            let decoder = flate2::read::ZlibDecoder::new(&data[..]);
            // The end is often missing, but what comes before it can be read.
            let result = decoder.take(MOST).read_to_end(&mut unpacked);
            if unpacked.is_empty() && !data.is_empty() {
                result.map_err(|_| tr!("This document is damaged").to_owned())?;
            }
            data = match settings.get(i).and_then(Object::dict) {
                Some(settings) => self.predict(settings, unpacked)?,
                None => unpacked,
            };
        }
        Ok(data)
    }

    /// Rows that only say how they differ from the last one, as in PNG
    fn predict(&self, settings: &Dict, data: Vec<u8>) -> Result<Vec<u8>, String> {
        let int = |key, or| {
            let value = self.entry(settings, key).and_then(|o| o.int());
            value.unwrap_or(or).clamp(0, 1 << 20) as usize
        };
        let kind = int("Predictor", 1);
        if kind < 2 {
            return Ok(data);
        }
        if kind < 10 {
            return Err(tr!("This document uses a feature that isn’t supported").into());
        }
        let bits = int("Colors", 1) * int("BitsPerComponent", 8);
        let (pixel, row) = (
            bits.div_ceil(8).max(1),
            (bits * int("Columns", 1)).div_ceil(8).max(1),
        );
        let mut above = vec![0_u8; row];
        let mut all = Vec::with_capacity(data.len());
        for line in data.chunks(row + 1) {
            let mut now = line[1..].to_vec();
            now.resize(row, 0);
            for i in 0..row {
                let left = if i >= pixel { now[i - pixel] } else { 0 };
                let corner = if i >= pixel { above[i - pixel] } else { 0 };
                let (a, b, c) = (i32::from(left), i32::from(above[i]), i32::from(corner));
                let guess = match line[0] {
                    1 => left,
                    2 => above[i],
                    3 => ((a + b) / 2) as u8,
                    4 => {
                        let p = a + b - c;
                        let (pa, pb, pc) = ((p - a).abs(), (p - b).abs(), (p - c).abs());
                        match () {
                            () if pa <= pb && pa <= pc => left,
                            () if pb <= pc => above[i],
                            () => corner,
                        }
                    }
                    _ => 0,
                };
                now[i] = now[i].wrapping_add(guess);
            }
            all.extend(&now);
            above = now;
        }
        Ok(all)
    }

    // -- Pages ----------------------------------------------------------------------

    pub fn sheets(&self) -> Vec<Sheet> {
        let root = self.trailer.get("Root").map(|r| self.resolve(r));
        let pages = root.as_ref().and_then(Object::dict);
        let Some(Object::Ref(pages)) = pages.and_then(|r| r.get("Pages")) else {
            return Vec::new();
        };
        let mut sheets = Vec::new();
        let mut seen = HashSet::new();
        let none = Dict::default();
        self.walk(*pages, &none, &mut seen, &mut sheets, 0);
        sheets
    }

    fn walk(
        &self,
        number: u32,
        above: &Dict,
        seen: &mut HashSet<u32>,
        sheets: &mut Vec<Sheet>,
        depth: usize,
    ) {
        if depth > DEPTH || sheets.len() >= MOST_PAGES || !seen.insert(number) {
            return;
        }
        let object = self.get(number);
        let Some(dict) = object.dict() else {
            return;
        };
        let mut known = above.clone();
        for key in ["MediaBox", "CropBox", "Rotate", "Resources"] {
            if let Some(value) = dict.get(key) {
                known.set(key, value.clone());
            }
        }
        if let Some(Object::Array(kids)) = self.entry(dict, "Kids") {
            for kid in kids {
                if let Object::Ref(kid) = kid {
                    self.walk(kid, &known, seen, sheets, depth + 1);
                }
            }
            return;
        }
        let area = |key| {
            let [a, b, c, d]: [f64; 4] = self.numbers(&known, key)?;
            Some([a.min(c), b.min(d), a.max(c), b.max(d)])
        };
        let media = area("MediaBox").unwrap_or([0.0, 0.0, 612.0, 792.0]);
        let [l, b, r, t] = area("CropBox").unwrap_or(media);
        let cut = [
            l.max(media[0]),
            b.max(media[1]),
            r.min(media[2]),
            t.min(media[3]),
        ];
        let has_size = cut[2] - cut[0] >= 1.0 && cut[3] - cut[1] >= 1.0;
        let angle = self.entry(&known, "Rotate").and_then(|r| r.number());
        sheets.push(Sheet {
            number,
            area: if has_size { cut } else { media },
            angle: ((angle.unwrap_or(0.0) / 90.0).round() as i32 * 90).rem_euclid(360),
            resources: known
                .get("Resources")
                .cloned()
                .unwrap_or(Object::Dict(Dict::default())),
        });
    }

    /// The annotations of a page, each with its number if it has one
    pub fn annotations(&self, page: u32) -> Vec<Object> {
        let page = self.get(page);
        match page.dict().and_then(|p| self.entry(p, "Annots")) {
            Some(Object::Array(all)) => all,
            _ => Vec::new(),
        }
    }

    /// Have exactly these pages, which are objects of this document already.
    pub fn set_pages(&mut self, pages: &[u32]) {
        let all = Dict::new([
            ("Type", Object::name("Pages")),
            (
                "Kids",
                Object::Array(pages.iter().map(|p| Object::Ref(*p)).collect()),
            ),
            ("Count", Object::Int(pages.len() as i64)),
        ]);
        let all = self.add(Object::Dict(all));
        for page in pages {
            if let Object::Dict(mut dict) = self.get(*page) {
                dict.set("Parent", Object::Ref(all));
                self.change(*page, Object::Dict(dict));
            }
        }
        let root = Dict::new([
            ("Type", Object::name("Catalog")),
            ("Pages", Object::Ref(all)),
        ]);
        let root = self.add(Object::Dict(root));
        self.trailer = Dict::new([("Root", Object::Ref(root))]);
    }

    /// Forget what the document says about its content elsewhere: tags for screen readers, forms, files in it, and
    /// notes of programs. All of it can repeat what was hidden on a page.
    pub fn strip(&mut self) {
        let Some(Object::Ref(root)) = self.trailer.get("Root").cloned() else {
            return;
        };
        if let Object::Dict(mut dict) = self.get(root) {
            for key in [
                "StructTreeRoot",
                "MarkInfo",
                "Metadata",
                "PieceInfo",
                "AcroForm",
                "Threads",
                "OCProperties",
                "Perms",
                "AF",
            ] {
                dict.remove(key);
            }
            // Links in the document need the names of places.
            let names = self.entry(&dict, "Names");
            dict.remove("Names");
            if let Some(places) = names
                .as_ref()
                .and_then(Object::dict)
                .and_then(|n| n.get("Dests"))
            {
                let names = Dict::new([("Dests", places.clone())]);
                dict.set("Names", Object::Dict(names));
            }
            self.change(root, Object::Dict(dict));
        }
        self.trailer.remove("Info");
        for sheet in self.sheets() {
            let Object::Dict(mut dict) = self.get(sheet.number) else {
                continue;
            };
            for key in ["AF", "Metadata", "PieceInfo"] {
                dict.remove(key);
            }
            if let Some(Object::Array(mut all)) = self.entry(&dict, "Annots") {
                let is_file = |one: &Object| {
                    let one = self.resolve(one);
                    let kind = one.dict().and_then(|d| self.entry(d, "Subtype"));
                    kind == Some(Object::name("FileAttachment"))
                };
                all.retain(|one| !is_file(one));
                dict.set("Annots", Object::Array(all));
            }
            self.change(sheet.number, Object::Dict(dict));
        }
    }

    /// A page as something that can be put on others, with its annotations as they look. Its lower left corner is
    /// where it is on the page, and it isn't turned.
    pub fn as_form(&mut self, sheet: &Sheet) -> Result<u32, String> {
        let page = self.get(sheet.number);
        let page = page.dict().cloned().unwrap_or_default();
        let bounds = Object::numbers(&sheet.area);
        let form = |resources: Object| {
            Dict::new([
                ("Type", Object::name("XObject")),
                ("Subtype", Object::name("Form")),
                ("BBox", bounds.clone()),
                ("Resources", resources),
            ])
        };
        let contents = page.get("Contents").map(|c| self.resolve(c));
        let mut dict = form(sheet.resources.clone());
        if let Some(group) = page.get("Group") {
            dict.set("Group", group.clone());
        }
        let content = match contents {
            Some(Object::Stream(old, data)) => {
                // As it is, however it is packed
                for key in ["Filter", "DecodeParms"] {
                    if let Some(value) = old.get(key) {
                        dict.set(key, value.clone());
                    }
                }
                self.add(Object::Stream(dict, data))
            }
            Some(Object::Array(parts)) => {
                let mut all = Vec::new();
                for part in parts {
                    if let Object::Stream(dict, data) = self.resolve(&part) {
                        all.extend(self.unpack(&dict, &data)?);
                        all.push(b'\n');
                    }
                }
                self.add_stream(dict, all)
            }
            _ => self.add_stream(dict, Vec::new()),
        };
        let mut drawn = "q /Page Do Q\n".to_owned();
        let mut objects = Dict::new([("Page", Object::Ref(content))]);
        for (i, annotation) in self.annotations(sheet.number).iter().enumerate() {
            if let Some((look, matrix)) = self.look_of(annotation) {
                let numbers = matrix.map(|n| format!("{n:.5}")).join(" ");
                drawn += &format!("q {numbers} cm /Look{i} Do Q\n");
                objects.set(&format!("Look{i}"), Object::Ref(look));
            }
        }
        let resources = Dict::new([("XObject", Object::Dict(objects))]);
        Ok(self.add_stream(form(Object::Dict(resources)), drawn.into_bytes()))
    }

    /// What an annotation looks like when it is printed, and where to put that
    fn look_of(&self, annotation: &Object) -> Option<(u32, [f64; 6])> {
        const HIDDEN: i64 = 2;
        const PRINTED: i64 = 4;
        let annotation = self.resolve(annotation);
        let dict = annotation.dict()?;
        let flags = self.entry(dict, "F").and_then(|f| f.int()).unwrap_or(0);
        let is_popup = dict.get("Subtype").is_some_and(|s| s.is_name("Popup"));
        if flags & HIDDEN != 0 || flags & PRINTED == 0 || is_popup {
            return None;
        }
        let looks = self.entry(dict, "AP")?;
        let mut look = looks.dict()?.get("N")?.clone();
        // There can be one for each state, such as of a check box.
        if let Object::Dict(states) = self.resolve(&look) {
            let Some(Object::Name(state)) = self.entry(dict, "AS") else {
                return None;
            };
            look = states.get(&state)?.clone();
        }
        let Object::Ref(number) = look else {
            return None;
        };
        let look = self.get(number);
        let Object::Stream(form, _) = &look else {
            return None;
        };
        let [a, b, c, d] = self.numbers(dict, "Rect")?;
        let [l, t, r, u] = self.numbers(form, "BBox")?;
        let own: Option<[f64; 6]> = self.numbers(form, "Matrix");
        let own = own.unwrap_or([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
        let corners: [(f64, f64); 4] = [(l, t), (r, t), (l, u), (r, u)];
        let corners = corners.map(|p| apply(own, p));
        let edge = |f: fn(f64, f64) -> f64, or: f64| {
            let x = corners.iter().map(|p| p.0).fold(or, f);
            (x, corners.iter().map(|p| p.1).fold(or, f))
        };
        let (low, high) = (edge(f64::min, f64::MAX), edge(f64::max, f64::MIN));
        let scale = |to: f64, from: f64| if from.abs() > 1e-9 { to / from } else { 1.0 };
        let (rect_x, rect_y): (f64, f64) = (f64::min(a, c), f64::min(b, d));
        let sx = scale(f64::abs(c - a), high.0 - low.0);
        let sy = scale(f64::abs(d - b), high.1 - low.1);
        Some((
            number,
            [sx, 0.0, 0.0, sy, rect_x - low.0 * sx, rect_y - low.1 * sy],
        ))
    }

    // -- Writing ----------------------------------------------------------------------

    /// All that can be reached, as a new file
    pub fn write(&self) -> Vec<u8> {
        let mut writer = Writer {
            out: b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n".to_vec(),
            numbers: HashMap::new(),
            queue: Vec::new(),
        };
        let mut trailer = Vec::new();
        let mut kept = Dict::default();
        for key in ["Root", "Info"] {
            if let Some(value) = self.trailer.get(key) {
                kept.set(key, value.clone());
            }
        }
        writer.dict(&kept, None, &mut trailer);
        let mut offsets: BTreeMap<u32, usize> = BTreeMap::new();
        let mut done = 0;
        while let Some(old) = writer.queue.get(done).copied() {
            done += 1;
            let object = self.get(old);
            let mut text = Vec::new();
            match &object {
                Object::Stream(dict, data) => {
                    let data = self.bytes(data);
                    writer.dict(dict, Some(data.len()), &mut text);
                    text.extend(b"\nstream\n");
                    text.extend(data);
                    text.extend(b"\nendstream");
                }
                object => writer.object(object, &mut text),
            }
            offsets.insert(done as u32, writer.out.len());
            writer.out.extend(format!("{done} 0 obj\n").bytes());
            writer.out.extend(text);
            writer.out.extend(b"\nendobj\n");
        }
        let start = writer.out.len();
        let mut out = writer.out;
        out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", done + 1).bytes());
        for offset in offsets.values() {
            out.extend(format!("{offset:010} 00000 n \n").bytes());
        }
        // The size of the table belongs into it as well.
        let end = trailer.len() - 2;
        out.extend(b"trailer\n");
        out.extend(&trailer[..end]);
        out.extend(format!(" /Size {} >>\nstartxref\n{start}\n%%EOF\n", done + 1).bytes());
        out
    }
}

/// Gives new numbers to objects, one after the other, when they are first mentioned.
struct Writer {
    out: Vec<u8>,
    numbers: HashMap<u32, u32>,
    /// The old numbers, in the order of the new ones
    queue: Vec<u32>,
}

/// Numbers as others can read them: without an exponent, and with as many digits as matter
pub fn write_number(number: f64) -> String {
    write_digits(number, 5)
}

fn write_digits(number: f64, digits: usize) -> String {
    let number = if number.is_finite() { number } else { 0.0 };
    let text = format!("{number:.digits$}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" { "0" } else { text }.to_owned()
}

impl Writer {
    fn number(&mut self, old: u32) -> u32 {
        if let Some(number) = self.numbers.get(&old) {
            return *number;
        }
        self.queue.push(old);
        let number = self.queue.len() as u32;
        self.numbers.insert(old, number);
        number
    }

    fn name(name: &str, out: &mut Vec<u8>) {
        out.push(b'/');
        for c in name.chars() {
            // They were bytes once.
            let byte = u8::try_from(u32::from(c)).unwrap_or(b'?');
            let is_plain = byte.is_ascii_graphic() && !is_delimiter(byte) && byte != b'#';
            match is_plain {
                true => out.push(byte),
                false => out.extend(format!("#{byte:02X}").bytes()),
            }
        }
    }

    fn dict(&mut self, dict: &Dict, length: Option<usize>, out: &mut Vec<u8>) {
        out.extend(b"<<");
        for (key, value) in &dict.0 {
            if length.is_some() && key == "Length" {
                continue;
            }
            out.push(b' ');
            Self::name(key, out);
            out.push(b' ');
            self.object(value, out);
        }
        if let Some(length) = length {
            out.extend(format!(" /Length {length}").bytes());
        }
        out.extend(b">>");
    }

    fn object(&mut self, object: &Object, out: &mut Vec<u8>) {
        match object {
            Object::Null => out.extend(b"null"),
            Object::Bool(value) => out.extend(value.to_string().bytes()),
            Object::Int(value) => out.extend(value.to_string().bytes()),
            Object::Real(value) => {
                // Those of others stay as they are. Sizes of fonts can be small.
                out.extend(write_digits(*value, 10).bytes());
            }
            Object::Text(text) => {
                out.push(b'<');
                text.iter()
                    .for_each(|b| out.extend(format!("{b:02X}").bytes()));
                out.push(b'>');
            }
            Object::Name(name) => Self::name(name, out),
            Object::Array(all) => {
                out.push(b'[');
                for (i, one) in all.iter().enumerate() {
                    if i > 0 {
                        out.push(b' ');
                    }
                    self.object(one, out);
                }
                out.push(b']');
            }
            // A stream is always an object of its own.
            Object::Dict(dict) | Object::Stream(dict, _) => self.dict(dict, None, out),
            Object::Ref(old) => {
                let number = self.number(*old);
                out.extend(format!("{number} 0 R").bytes());
            }
        }
    }
}

/// A picture as an object: a JPEG as it is
pub fn image(document: &mut Document, jpeg: Vec<u8>, (width, height): (u32, u32)) -> u32 {
    let dict = Dict::new([
        ("Type", Object::name("XObject")),
        ("Subtype", Object::name("Image")),
        ("Width", Object::Int(width.into())),
        ("Height", Object::Int(height.into())),
        ("ColorSpace", Object::name("DeviceRGB")),
        ("BitsPerComponent", Object::Int(8)),
        ("Filter", Object::name("DCTDecode")),
    ]);
    document.add(Object::Stream(dict, Data::Own(jpeg)))
}

/// Pages for tests, each with a content of its own. The second one is turned.
#[cfg(test)]
pub fn sample() -> Vec<u8> {
    let mut document = Document::empty();
    let pages: Vec<u32> = (0..3)
        .map(|i| {
            let content = format!("% secret{i}\n1 0 0 rg 0 0 {} 100 re f", 50 + i);
            let content = document.add(Object::Stream(
                Dict::default(),
                Data::Own(content.into_bytes()),
            ));
            let angle = if i == 1 { 90 } else { 0 };
            let page = Dict::new([
                ("Type", Object::name("Page")),
                ("MediaBox", Object::numbers(&[0.0, 0.0, 200.0, 100.0])),
                ("Rotate", Object::Int(angle)),
                ("Contents", Object::Ref(content)),
                ("Resources", Object::Dict(Dict::default())),
            ]);
            document.add(Object::Dict(page))
        })
        .collect();
    document.set_pages(&pages);
    document.write()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Option<Object> {
        Parser::new(text.as_bytes(), 0).object(0)
    }

    #[test]
    fn objects() {
        let text = "<</A 1/B[true -2.5 null (a\\(\\051\\n(b)) <4 1 4>]/C 12 0 R /D#20E/F % x\n>>";
        let Some(Object::Dict(dict)) = parse(text) else {
            panic!("no dictionary");
        };
        assert_eq!(dict.get("A"), Some(&Object::Int(1)));
        assert_eq!(dict.get("C"), Some(&Object::Ref(12)));
        assert_eq!(dict.get("D E"), Some(&Object::name("F")));
        let Some(Object::Array(all)) = dict.get("B") else {
            panic!("no array");
        };
        assert_eq!(all[1], Object::Real(-2.5));
        assert_eq!(all[3], Object::Text(b"a()\n(b)".to_vec()));
        assert_eq!(all[4], Object::Text(b"A@".to_vec()));
        for broken in ["", "<<", "[1", "(a", "<</A>>", "<41", "wat"] {
            assert_eq!(parse(broken), None, "{broken}");
        }
        assert_eq!(parse(&"[".repeat(1000)), None);
    }

    #[test]
    fn there_and_back() {
        let document = Document::read(sample()).unwrap();
        let sheets = document.sheets();
        assert_eq!(sheets.len(), 3);
        assert_eq!(sheets[0].size(), (200.0, 100.0));
        assert_eq!(sheets[1].size(), (100.0, 200.0));
        let again = Document::read(document.write()).unwrap();
        assert_eq!(again.sheets().len(), 3);
    }

    #[test]
    fn damaged_tables() {
        let text = String::from_utf8_lossy(&sample()).into_owned();
        let start = text.rfind("startxref").unwrap();
        // One has no table that can be found, the other is wrong about where things are.
        for data in [
            sample()[..sample().len() - (text.len() - start)].to_vec(),
            [b"some junk\n".to_vec(), sample()].concat(),
        ] {
            let document = Document::read(data).unwrap();
            assert_eq!(document.sheets().len(), 3);
        }
        assert!(Document::read(b"hello".to_vec()).is_err());
        assert!(Document::read(Vec::new()).is_err());
    }

    #[test]
    fn packed_objects() {
        // As newer programs write it: objects in a stream, and a table that is one
        let mut out = b"%PDF-1.5\n".to_vec();
        let root = "<</Type/Catalog/Pages 2 0 R>>";
        let inside = format!(
            "1 0 2 {} {root}<</Type/Pages/Kids[3 0 R]/Count 1>>",
            root.len()
        );
        let first = inside.find("<<").unwrap();
        let pack = out.len();
        let mut raw = Vec::new();
        let level = flate2::Compression::default();
        let mut encoder = flate2::write::ZlibEncoder::new(&mut raw, level);
        encoder.write_all(inside.as_bytes()).unwrap();
        encoder.finish().unwrap();
        out.extend(
            format!(
                "4 0 obj<</Type/ObjStm/N 2/First {first}/Filter/FlateDecode/Length {}>>stream\n",
                raw.len()
            )
            .bytes(),
        );
        out.extend(raw);
        out.extend(b"\nendstream endobj\n");
        let page = out.len();
        out.extend(b"3 0 obj<</Type/Page/Parent 2 0 R/MediaBox[0 0 10 20]>>endobj\n");
        let table = out.len();
        let mut rows = vec![0, 0, 0, 0];
        rows.extend([2, 0, 4, 0, 2, 0, 4, 1]);
        for at in [page, pack, table] {
            rows.extend([1, (at >> 8) as u8, at as u8, 0]);
        }
        out.extend(b"5 0 obj<</Type/XRef/W[1 2 1]/Size 6/Root 1 0 R/Length 24>>stream\n");
        out.extend(&rows);
        out.extend(format!("\nendstream endobj\nstartxref\n{table}\n%%EOF").bytes());
        let document = Document::read(out).unwrap();
        assert_eq!(document.sheets()[0].size(), (10.0, 20.0));
    }

    #[test]
    fn rows_that_say_how_they_differ() {
        let document = Document::empty();
        let settings = Dict::new([("Predictor", Object::Int(12)), ("Columns", Object::Int(3))]);
        let rows = vec![1, 1, 1, 1, 2, 1, 1, 1, 0, 9, 9, 9];
        let data = document.predict(&settings, rows).unwrap();
        assert_eq!(data, [1, 2, 3, 2, 3, 4, 9, 9, 9]);
    }

    #[test]
    fn where_points_are() {
        let sheet = |angle| Sheet {
            number: 1,
            area: [10.0, 20.0, 210.0, 120.0],
            angle,
            resources: Object::Null,
        };
        let corner = |angle| apply(sheet(angle).to_page(), (0.0, 0.0));
        // The corner that one sees at the top left
        assert_eq!(corner(0), (10.0, 120.0));
        assert_eq!(corner(90), (10.0, 20.0));
        assert_eq!(corner(180), (210.0, 20.0));
        assert_eq!(corner(270), (210.0, 120.0));
        for angle in [0, 90, 180, 270] {
            let sheet = sheet(angle);
            let (x, y) = apply(sheet.to_page(), sheet.size());
            assert!([10.0, 210.0].contains(&x) && [20.0, 120.0].contains(&y));
        }
    }

    #[test]
    fn numbers_for_others() {
        assert_eq!(write_number(1.0), "1");
        assert_eq!(write_number(-0.000_000_1), "0");
        assert_eq!(write_number(0.125), "0.125");
        assert_eq!(write_number(f64::NAN), "0");
    }
}
