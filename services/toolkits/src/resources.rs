//! Resources in files for Windows: bitmaps, icons, texts and so on. They are in three layers of
//! folders, by what they are, their name and their language.

use std::borrow::Cow;
use std::cell::Cell;
use std::collections::BTreeMap;

/// More entries than any file has. One that says so is broken.
const MOST: usize = 100_000;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Name {
    /// These have to come first, in the order of the alphabet.
    Text(Vec<u16>),
    Number(u32),
}

impl Name {
    /// A number, or a text as it is
    pub fn new(name: &str) -> Self {
        let number = name.parse().map(Self::Number);
        number.unwrap_or_else(|_| Self::Text(name.encode_utf16().collect()))
    }
}

/// What it is, its name and its language
pub type Key = (Name, Name, u32);

/// Where they are when the file is in memory, and how large
pub type Places = BTreeMap<Key, (u32, u32)>;

pub enum Data<'a> {
    New(Cow<'a, [u8]>),
    /// It is in the file already, at an address and with a size.
    Old(u32, u32),
}

pub fn u16_at(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(data.get(at..at + 2)?.try_into().ok()?))
}

pub fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

pub fn put(data: &mut [u8], at: usize, value: u32) {
    data[at..at + 4].copy_from_slice(&value.to_le_bytes());
}

/// All resources. `data` begins with the first folder.
pub fn read(data: &[u8]) -> Option<Places> {
    let left = Cell::new(MOST);
    // The name, and where it is
    let entries = |folder: u32| -> Option<Vec<(Name, u32)>> {
        let folder = (folder & 0x7fff_ffff) as usize;
        let count =
            usize::from(u16_at(data, folder + 12)?) + usize::from(u16_at(data, folder + 14)?);
        left.set(left.get().checked_sub(count + 1)?);
        let entry = |i: usize| {
            let name = u32_at(data, folder + 16 + 8 * i)?;
            let name = match name & 0x8000_0000 {
                0 => Name::Number(name),
                _ => {
                    let at = (name & 0x7fff_ffff) as usize;
                    let length = usize::from(u16_at(data, at)?);
                    let text = (0..length).map(|i| u16_at(data, at + 2 + 2 * i));
                    Name::Text(text.collect::<Option<_>>()?)
                }
            };
            Some((name, u32_at(data, folder + 20 + 8 * i)?))
        };
        (0..count).map(entry).collect()
    };
    let mut all = Places::new();
    for (kind, names) in entries(0)? {
        for (name, languages) in entries(names)? {
            for (language, leaf) in entries(languages)? {
                let Name::Number(language) = language else {
                    return None;
                };
                let place = (
                    u32_at(data, leaf as usize)?,
                    u32_at(data, leaf as usize + 4)?,
                );
                all.insert((kind.clone(), name.clone(), language), place);
            }
        }
    }
    Some(all)
}

/// The folders and what is new, for `address`
pub fn write(all: &BTreeMap<Key, Data>, address: u32) -> Vec<u8> {
    type Languages<'a> = Vec<(u32, &'a Data<'a>)>;
    let mut tree: BTreeMap<&Name, BTreeMap<&Name, Languages>> = BTreeMap::new();
    for ((kind, name, language), content) in all {
        let names = tree.entry(kind).or_default();
        names.entry(name).or_default().push((*language, content));
    }
    let folder = |entries: usize| 16 + 8 * entries;
    let names = tree.values().map(|names| folder(names.len()));
    let languages = tree
        .values()
        .flat_map(|n| n.values().map(|l| folder(l.len())));
    let folders = folder(tree.len()) + names.sum::<usize>() + languages.sum::<usize>();
    let mut out = vec![0; folders + 16 * all.len()];
    let (mut next, mut next_leaf) = (folder(tree.len()), folders);

    let head = |out: &mut Vec<u8>, at: usize, texts: usize, count: usize| {
        put(out, at + 12, (texts | (count - texts) << 16) as u32);
    };
    let entry = |out: &mut Vec<u8>, at: usize, name: &Name, to: usize, is_folder: bool| {
        let id = match name {
            Name::Number(number) => *number,
            Name::Text(text) => {
                let at = out.len() as u32;
                out.extend((text.len() as u16).to_le_bytes());
                out.extend(text.iter().flat_map(|c| c.to_le_bytes()));
                at | 0x8000_0000
            }
        };
        put(out, at, id);
        put(out, at + 4, to as u32 | u32::from(is_folder) << 31);
    };
    let texts = |names: &mut dyn Iterator<Item = &&Name>| {
        names.filter(|n| matches!(n, Name::Text(_))).count()
    };
    let mut leaves = Vec::new();
    head(&mut out, 0, texts(&mut tree.keys()), tree.len());
    for (i, (kind, names)) in tree.iter().enumerate() {
        let here = next;
        next += folder(names.len());
        entry(&mut out, folder(i), kind, here, true);
        head(&mut out, here, texts(&mut names.keys()), names.len());
        for (i, (name, languages)) in names.iter().enumerate() {
            let place = next;
            next += folder(languages.len());
            entry(&mut out, here + folder(i), name, place, true);
            head(&mut out, place, 0, languages.len());
            for (i, (language, content)) in languages.iter().enumerate() {
                let language = Name::Number(*language);
                entry(&mut out, place + folder(i), &language, next_leaf, false);
                leaves.push((next_leaf, *content));
                next_leaf += 16;
            }
        }
    }
    for (leaf, content) in leaves {
        let (place, size) = match content {
            Data::Old(place, size) => (*place, *size),
            Data::New(content) => {
                out.resize(out.len().next_multiple_of(8), 0);
                let place = address + out.len() as u32;
                out.extend_from_slice(content);
                (place, content.len() as u32)
            }
        };
        put(&mut out, leaf, place);
        put(&mut out, leaf + 4, size);
    }
    out
}
