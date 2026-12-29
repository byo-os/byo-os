//! What there is to send: all files in what someone has chosen, and reading them without mixing up two versions of one.

use std::fs::{self, File, Metadata, OpenOptions};
use std::io;
use std::os::unix::fs::{FileExt as _, MetadataExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};

use rustix::fs::OFlags;

use super::{CHUNK, DEEPEST, Entry, Hash, MOST_ITEMS, Offer, TOP, Top};
use crate::names::is_possible;
use crate::outside::HIDDEN;

pub struct Item {
    pub from: PathBuf,
    pub entry: Entry,
}

#[derive(Default)]
pub struct List {
    pub items: Vec<Item>,
    /// What can't be sent: links, devices, names that aren't text, and what can't be read
    pub left_out: u64,
    pub bytes: u64,
}

/// Changes with everything that is written to a file, also if it gets its old time and size back
fn stamp(facts: &Metadata) -> String {
    let mut hasher = blake3::Hasher::new();
    let numbers = [
        facts.dev(),
        facts.ino(),
        facts.size(),
        facts.mtime().cast_unsigned(),
        facts.mtime_nsec().cast_unsigned(),
        facts.ctime().cast_unsigned(),
        facts.ctime_nsec().cast_unsigned(),
    ];
    numbers.iter().for_each(|n| {
        hasher.update(&n.to_be_bytes());
    });
    hasher.finalize().to_hex()[..16].to_owned()
}

fn describe(entry: &mut Entry, facts: &Metadata) {
    entry.size = facts.size();
    entry.modified = facts.mtime().try_into().unwrap_or(0);
    entry.stamp = stamp(facts);
    entry.run = facts.mode() & 0o100 != 0;
}

/// All that is in these files and folders, always in the same order. `go_on` says whether anyone still wants to know.
pub fn scan(paths: &[PathBuf], go_on: &dyn Fn() -> bool) -> io::Result<List> {
    let mut list = List::default();
    for path in paths {
        // A link that someone has chosen means what it leads to, but not those inside, which could lead anywhere.
        let facts = fs::metadata(path)?;
        let name = path.file_name().and_then(|n| n.to_str());
        match name.filter(|n| is_possible(n)) {
            Some(name) => add(path, &facts, vec![name.to_owned()], &mut list, go_on)?,
            None => list.left_out += 1,
        }
    }
    Ok(list)
}

fn add(
    from: &Path,
    facts: &Metadata,
    path: Vec<String>,
    list: &mut List,
    go_on: &dyn Fn() -> bool,
) -> io::Result<()> {
    if !go_on() {
        return Err(io::ErrorKind::Interrupted.into());
    }
    if list.items.len() as u64 >= MOST_ITEMS {
        return Err(io::Error::other("there are too many items"));
    }
    if path.len() > DEEPEST || !(facts.is_file() || facts.is_dir()) {
        list.left_out += 1;
        return Ok(());
    }
    let mut entry = Entry {
        n: list.items.len() as u32,
        path: path.clone(),
        folder: facts.is_dir(),
        ..Entry::default()
    };
    if facts.is_file() {
        describe(&mut entry, facts);
        list.bytes += entry.size;
        let from = from.to_owned();
        list.items.push(Item { from, entry });
        return Ok(());
    }
    list.items.push(Item {
        from: from.to_owned(),
        entry,
    });
    let Ok(folder) = fs::read_dir(from) else {
        list.left_out += 1;
        return Ok(());
    };
    let mut inside: Vec<_> = folder.flatten().map(|e| e.file_name()).collect();
    inside.sort();
    for name in inside {
        let file = from.join(&name);
        // What we are getting ourselves right now isn't complete.
        let name = name
            .to_str()
            .filter(|n| is_possible(n) && !n.starts_with(HIDDEN));
        let facts = fs::symlink_metadata(&file);
        match (name, facts) {
            (Some(name), Ok(facts)) => {
                let path = path.iter().cloned().chain([name.to_owned()]).collect();
                add(&file, &facts, path, list, go_on)?;
            }
            _ => list.left_out += 1,
        }
    }
    Ok(())
}

impl List {
    /// Fill in what others see of it.
    pub fn describe(&self, offer: &mut Offer) {
        let top = self.items.iter().filter(|i| i.entry.path.len() == 1);
        let top = top.map(|i| Top {
            name: i.entry.path[0].clone(),
            folder: i.entry.folder,
        });
        offer.top = top.take(TOP).collect();
        offer.items = self.items.len() as u64;
        offer.bytes = self.bytes;
    }
}

#[derive(Debug, PartialEq)]
pub enum Trouble {
    /// It isn't the file any more that is in the list.
    Changed,
    /// It is gone, or can't be read.
    Unreadable,
}

impl Item {
    fn open(&self) -> io::Result<File> {
        let mut options = OpenOptions::new();
        options.read(true);
        if self.entry.path.len() > 1 {
            options.custom_flags(OFlags::NOFOLLOW.bits().cast_signed());
        }
        options.open(&self.from)
    }

    /// Read a chunk into `to`.
    pub fn read(&self, chunk: u32, to: &mut Vec<u8>) -> Result<Hash, Trouble> {
        self.read_at(u64::from(chunk) * CHUNK, CHUNK, to)?;
        Ok(*blake3::hash(to).as_bytes())
    }

    /// Read so many bytes, or fewer at the end. That is only right if the file is the same before and after.
    pub fn read_at(&self, place: u64, most: u64, to: &mut Vec<u8>) -> Result<(), Trouble> {
        let file = self.open().map_err(|_| Trouble::Unreadable)?;
        let is_same = || {
            let facts = file.metadata().map_err(|_| Trouble::Unreadable)?;
            match facts.is_file() && stamp(&facts) == self.entry.stamp {
                true => Ok(()),
                false => Err(Trouble::Changed),
            }
        };
        is_same()?;
        to.resize(self.entry.size.saturating_sub(place).min(most) as usize, 0);
        file.read_exact_at(to, place).map_err(|e| match e.kind() {
            io::ErrorKind::UnexpectedEof => Trouble::Changed,
            _ => Trouble::Unreadable,
        })?;
        is_same()
    }

    /// Look at a file again that has changed.
    pub fn renew(&mut self) -> Result<(), Trouble> {
        let facts = self.open().and_then(|f| f.metadata());
        let facts = facts.ok().filter(Metadata::is_file);
        describe(&mut self.entry, &facts.ok_or(Trouble::Unreadable)?);
        Ok(())
    }
}
