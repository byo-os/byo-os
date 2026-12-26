//! Programs and libraries for Windows, as files. This adds a section with other resources to one,
//! and takes it away again. All that was there before stays where it is, and the section also has
//! a copy of the header, which is the only thing that changes. So one always gets back exactly the
//! file that was there, without another copy of it.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use crate::resources::{self, Data, Key, Places, put, u16_at, u32_at};

/// What Wine has in its own files, after the first header. It loads the program itself from its own
/// folder then, and puts a new file in place of this one when it is updated.
const BUILTIN: &[u8] = b"Wine builtin DLL\0";
const BUILTIN_AT: usize = 0x40;

/// The name of our section, and what it begins with. That is followed by the version, the size
/// that the file had (0 if there was none) and that of its header, with 8 bytes each. Then come
/// the header and the resources.
const SECTION: &[u8] = b".byo\0\0\0\0";
const MARK: &[u8] = b"BYOICONS";
const HEAD: usize = 32;

/// How much of a file is enough for its header
const START: u64 = 0x2000;
/// No file that we change is larger, so that sizes always fit.
const LARGEST: usize = 1 << 29;
/// The most sections that Wine takes
const MOST_SECTIONS: usize = 96;

const WIDE: u16 = 0x20b;
const NARROW: u16 = 0x10b;

struct Section {
    /// It has 8 bytes.
    name: Vec<u8>,
    /// In memory
    address: u32,
    size: u32,
    /// In the file
    start: u32,
    length: u32,
}

struct Header {
    pe: usize,
    /// Where the optional header is, and in it, the places of resources and so on
    optional: usize,
    places: usize,
    /// Where the descriptions of the sections are
    table: usize,
    sections: Vec<Section>,
    /// What addresses and places in the file are multiples of
    in_memory: u32,
    in_file: u32,
    /// Of all of it in memory, and of the headers in the file
    image: u32,
    size: usize,
}

impl Header {
    fn read(file: &[u8]) -> Option<Self> {
        let pe = u32_at(file, 0x3c)? as usize;
        if file.get(..2)? != b"MZ" || file.get(pe..pe + 4)? != b"PE\0\0" {
            return None;
        }
        let optional = pe + 24;
        let places = optional
            + match u16_at(file, optional)? {
                WIDE => 112,
                NARROW => 96,
                _ => return None,
            };
        // The third place is that of the resources.
        if u32_at(file, places - 4)? < 3 {
            return None;
        }
        let table = optional + usize::from(u16_at(file, pe + 20)?);
        let section = |i: usize| {
            let at = table + 40 * i;
            Some(Section {
                name: file.get(at..at + 8)?.to_vec(),
                size: u32_at(file, at + 8)?,
                address: u32_at(file, at + 12)?,
                length: u32_at(file, at + 16)?,
                start: u32_at(file, at + 20)?,
            })
        };
        let count = usize::from(u16_at(file, pe + 6)?);
        let align = |at: usize| u32_at(file, optional + at).filter(|a| a.is_power_of_two());
        Some(Self {
            pe,
            optional,
            places,
            table,
            sections: (0..count).map(section).collect::<Option<_>>()?,
            in_memory: align(32)?,
            in_file: align(36)?,
            image: u32_at(file, optional + 56)?,
            size: u32_at(file, optional + 60)? as usize,
        })
    }

    /// Our section, which is always the last one
    fn ours(&self) -> Option<&Section> {
        self.sections.last().filter(|s| s.name == SECTION)
    }
}

fn u64_at(data: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(data.get(at..at + 8)?.try_into().ok()?))
}

pub fn is_builtin(file: &[u8]) -> bool {
    file.get(BUILTIN_AT..BUILTIN_AT + BUILTIN.len()) == Some(BUILTIN)
}

/// The resources that a file has
pub fn resources(file: &[u8]) -> Option<Places> {
    let header = Header::read(file)?;
    let address = u32_at(file, header.places + 16)?;
    let section = header.sections.iter().find(|s| {
        let inside = address.checked_sub(s.address);
        inside.is_some_and(|inside| inside < s.length)
    })?;
    let start = section.start as usize;
    let end = (start + section.length as usize).min(file.len());
    resources::read(file.get(start + (address - section.address) as usize..end)?)
}

/// The version of what was added to a file, if anything was
pub fn version(path: &Path) -> Option<u64> {
    let mut file = File::open(path).ok()?;
    let mut start = Vec::new();
    file.by_ref().take(START).read_to_end(&mut start).ok()?;
    let place = Header::read(&start)?.ours()?.start;
    file.seek(SeekFrom::Start(place.into())).ok()?;
    let mut head = [0; HEAD];
    file.read_exact(&mut head).ok()?;
    head.starts_with(MARK).then(|| u64_at(&head, 8))?
}

/// The file with other resources. With `is_new`, there was none before.
/// Nothing if there is no room for it, or if the file is unlike those that we know.
pub fn add(file: &[u8], all: &BTreeMap<Key, Data>, version: u64, is_new: bool) -> Option<Vec<u8>> {
    let old = Header::read(file)?;
    let entry = old.table + 40 * old.sections.len();
    let is_free = file.get(entry..entry + 40)?.iter().all(|b| *b == 0);
    if !is_free || entry + 40 > old.size || old.sections.len() >= MOST_SECTIONS {
        return None;
    }
    let ends = old.sections.iter().map(|s| {
        let size = u64::from(s.size.max(s.length));
        u64::from(s.address) + size
    });
    let end = ends.max().unwrap_or(0).max(old.image.into());
    let content = all.values().map(|d| match d {
        Data::New(content) => content.len(),
        Data::Old(..) => 0,
    });
    if file.len() + content.sum::<usize>() > LARGEST || end > LARGEST as u64 {
        return None;
    }
    if old.in_memory > 1 << 20 || old.in_file > 1 << 20 {
        return None;
    }
    let address = (end as u32).next_multiple_of(old.in_memory);
    let start = file.len().next_multiple_of(old.in_file as usize);
    let root = (HEAD + old.size).next_multiple_of(16);
    let resources = resources::write(all, address + root as u32);
    let size = (root + resources.len()) as u32;

    let mut out = file.to_vec();
    out.resize(start, 0);
    out.extend_from_slice(MARK);
    out.extend_from_slice(&version.to_le_bytes());
    let length = if is_new { 0 } else { file.len() as u64 };
    out.extend_from_slice(&length.to_le_bytes());
    out.extend_from_slice(&(old.size as u64).to_le_bytes());
    out.extend_from_slice(file.get(..old.size)?);
    out.resize(start + root, 0);
    out.extend_from_slice(&resources);
    out.resize(out.len().next_multiple_of(old.in_file as usize), 0);

    let count = old.sections.len() as u16 + 1;
    out[old.pe + 6..old.pe + 8].copy_from_slice(&count.to_le_bytes());
    let image = (address + size).next_multiple_of(old.in_memory);
    put(&mut out, old.optional + 56, image);
    // The sum of all of it, which only drivers need. 0 says that there is none.
    put(&mut out, old.optional + 64, 0);
    put(&mut out, old.places + 16, address + root as u32);
    put(&mut out, old.places + 20, resources.len() as u32);
    out[entry..entry + 8].copy_from_slice(SECTION);
    let length = (out.len() - start) as u32;
    // The last one says that it is data that can only be read.
    let numbers = [size, address, length, start as u32, 0, 0, 0, 0x4000_0040];
    for (i, number) in numbers.into_iter().enumerate() {
        put(&mut out, entry + 8 + 4 * i, number);
    }
    Some(out)
}

/// The file as it was before. It is empty if there was none.
pub fn restore(file: &[u8]) -> Option<Vec<u8>> {
    let header = Header::read(file)?;
    let start = header.ours()?.start as usize;
    if file.get(start..start + MARK.len())? != MARK {
        return None;
    }
    let length = usize::try_from(u64_at(file, start + 16)?).ok()?;
    let size = usize::try_from(u64_at(file, start + 24)?).ok()?;
    if length == 0 {
        return Some(Vec::new());
    }
    if length > start || size > length {
        return None;
    }
    let mut out = file[..length].to_vec();
    let saved = file.get(start + HEAD..start + HEAD + size)?;
    out[..size].copy_from_slice(saved);
    let old = Header::read(&out)?;
    (old.sections.len() + 1 == header.sections.len()).then_some(out)
}

/// A library with nothing in it, for the same kind of processor as another file
pub fn empty(like: &[u8]) -> Option<Vec<u8>> {
    let pe = u32_at(like, 0x3c)? as usize;
    let header = Header::read(like)?;
    let (machine, magic) = (u16_at(like, pe + 4)?, u16_at(like, header.optional)?);
    // It is a library, and can be anywhere in memory. Those for 32 bits say so.
    let (size, flags) = match magic {
        WIDE => (240, 0x2022),
        _ => (224, 0x2102),
    };
    let mut out = vec![0u8; 0x400];
    out[..2].copy_from_slice(b"MZ");
    let pe = 0x80;
    put(&mut out, 0x3c, pe as u32);
    out[BUILTIN_AT..BUILTIN_AT + BUILTIN.len()].copy_from_slice(BUILTIN);
    out[pe..pe + 4].copy_from_slice(b"PE\0\0");
    put(&mut out, pe + 4, machine.into());
    put(&mut out, pe + 20, size | flags << 16);
    let at = pe + 24;
    put(&mut out, at, magic.into());
    match magic {
        WIDE => put(&mut out, at + 28, 1),
        _ => put(&mut out, at + 28, 0x1000_0000),
    }
    let numbers = [
        (32, 0x1000),
        (36, 0x200),
        // Windows 6
        (40, 6),
        (48, 6),
        (56, 0x1000),
        (60, 0x400),
        // It has windows, and no code in its data.
        (68, 2 | 0x140 << 16),
        (size as usize - 16 * 8 - 4, 16),
    ];
    for (place, number) in numbers {
        put(&mut out, at + place, number);
    }
    Some(out)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::resources::Name;
    use std::borrow::Cow;

    pub type Content<'a> = (Key, &'a [u8]);

    /// A small library with some code, resources, and something after its last section, as Wine has
    /// names of functions there
    pub fn library(magic: u16, resources: &[Content]) -> Vec<u8> {
        let machine: u16 = if magic == WIDE { 0x8664 } else { 0x14c };
        let mut like = vec![0u8; 0x200];
        like[..2].copy_from_slice(b"MZ");
        put(&mut like, 0x3c, 0x40);
        like[0x40..0x44].copy_from_slice(b"PE\0\0");
        put(&mut like, 0x44, machine.into());
        put(&mut like, 0x58, magic.into());
        for (at, value) in [(32, 0x1000), (36, 0x200)] {
            put(&mut like, 0x58 + at, value);
        }
        let places = if magic == WIDE { 112 } else { 96 };
        put(&mut like, 0x58 + places - 4, 16);

        let mut out = empty(&like).unwrap();
        let (pe, at) = (0x80, 0x98);
        let all = resources.iter().map(|((kind, name, language), content)| {
            let key = (kind.clone(), name.clone(), *language);
            (key, Data::New(Cow::Borrowed(*content)))
        });
        let data = resources::write(&all.collect(), 0x2000);
        let length = data.len().next_multiple_of(0x200);
        out[pe + 6] = 2;
        let table = at + places + 16 * 8;
        let sections: [(&[u8], [u32; 4]); 2] = [
            (b".text", [0x123, 0x1000, 0x200, 0x400]),
            (b".rsrc", [data.len() as u32, 0x2000, length as u32, 0x600]),
        ];
        for (i, (name, numbers)) in sections.into_iter().enumerate() {
            let entry = table + 40 * i;
            out[entry..entry + name.len()].copy_from_slice(name);
            for (i, number) in numbers.into_iter().enumerate() {
                put(&mut out, entry + 8 + 4 * i, number);
            }
        }
        put(
            &mut out,
            at + 56,
            0x2000 + (data.len() as u32).next_multiple_of(0x1000),
        );
        put(&mut out, at + 64, 0x1234_5678);
        put(&mut out, at + places + 16, 0x2000);
        put(&mut out, at + places + 20, data.len() as u32);
        out.resize(0x600, 0xc3);
        out.extend_from_slice(&data);
        out.resize(0x600 + length, 0);
        out.extend_from_slice(b"names of functions");
        out
    }

    /// What a resource is in a file, found by its address in memory as Wine does it
    pub fn content<'a>(file: &'a [u8], key: &Key) -> Option<&'a [u8]> {
        let (address, size) = *resources(file)?.get(key)?;
        let header = Header::read(file)?;
        let section = header
            .sections
            .iter()
            .find(|s| (s.address..s.address + s.length).contains(&address))?;
        let start = (section.start + address - section.address) as usize;
        file.get(start..start + size as usize)
    }

    fn key(kind: u32, name: &str, language: u32) -> Key {
        (Name::Number(kind), Name::new(name), language)
    }

    #[test]
    fn sections_come_and_go() {
        for magic in [WIDE, NARROW] {
            let keys = [key(3, "1", 0), key(14, "FOLDER", 1033), key(16, "1", 1033)];
            let old: [&[u8]; 3] = [b"picture", b"group", b"version of the file"];
            let pairs: Vec<_> = keys.iter().cloned().zip(old).collect();
            let file = library(magic, &pairs);
            assert!(is_builtin(&file));
            assert_eq!(content(&file, &keys[1]), Some(old[1]));
            assert_eq!(restore(&file), None, "nothing was added");

            let mut all: BTreeMap<Key, Data> = resources(&file)
                .unwrap()
                .into_iter()
                .map(|(key, (place, size))| (key, Data::Old(place, size)))
                .collect();
            let picture = vec![7; 5000];
            all.insert(key(3, "2", 0), Data::New(Cow::Borrowed(&picture)));
            all.insert(keys[1].clone(), Data::New(Cow::Borrowed(b"another")));
            let new = add(&file, &all, 42, false).unwrap();
            assert_eq!(content(&new, &keys[0]), Some(old[0]));
            assert_eq!(content(&new, &keys[1]), Some(&b"another"[..]));
            assert_eq!(content(&new, &keys[2]), Some(old[2]));
            assert_eq!(content(&new, &key(3, "2", 0)), Some(&picture[..]));

            // The program is as it was, and sections are where they have to be.
            assert!(is_builtin(&new));
            assert_eq!(new[0x400..file.len()], file[0x400..]);
            let header = Header::read(&new).unwrap();
            assert_eq!(header.sections.len(), 3);
            let (rest, ours) = (&header.sections[1], &header.sections[2]);
            assert!(ours.address >= rest.address + rest.size && ours.address % 0x1000 == 0);
            assert_eq!(ours.start % 0x200, 0);
            assert_eq!((ours.start + ours.length) as usize, new.len());
            assert!(header.image >= ours.address + ours.size && header.image % 0x1000 == 0);

            assert_eq!(restore(&new).as_ref(), Some(&file));
            assert_eq!(restore(&new[..ours.start as usize]), None);
        }
    }

    #[test]
    fn no_room() {
        let mut file = library(WIDE, &[(key(3, "1", 0), b"picture")]);
        let header = Header::read(&file).unwrap();
        let all = BTreeMap::new();
        assert!(add(&file, &all, 1, false).is_some());
        file[header.table + 80] = 1;
        assert!(add(&file, &all, 1, false).is_none(), "something is there");
        assert!(add(b"MZ", &all, 1, false).is_none());
        assert!(add(&[0; 0x400], &all, 1, false).is_none());
    }

    #[test]
    fn new_libraries() {
        for magic in [WIDE, NARROW] {
            let like = library(magic, &[(key(3, "1", 0), b"picture")]);
            let mut all = BTreeMap::new();
            all.insert(key(3, "9", 0), Data::New(Cow::Borrowed(&b"new"[..])));
            let file = add(&empty(&like).unwrap(), &all, 1, true).unwrap();
            assert!(is_builtin(&file));
            assert_eq!(content(&file, &key(3, "9", 0)), Some(&b"new"[..]));
            let pe = u32_at(&file, 0x3c).unwrap() as usize;
            assert_eq!(u16_at(&file, pe + 4), u16_at(&like, 0x84));
            assert_eq!(restore(&file), Some(Vec::new()));
        }
    }
}
