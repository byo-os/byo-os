//! Making archives, and putting files into them.

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Read, Seek, Write};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

use flate2::Compression;
use flate2::write::GzEncoder;
use jiff::Timestamp;
use jiff::tz::TimeZone;
use zip::write::{FullFileOptions, SimpleFileOptions};
use zip::{CompressionMethod, DateTime, ZipWriter};

use crate::formats::{MAX_ENTRIES, Stoppable, too_many};
use crate::job::Job;
use crate::names::alternatives;
use crate::trouble::{Result, Trouble};
use byo_kit::tr;

pub const ZIP: &str = "application/zip";
pub const TAR: &str = "application/x-compressed-tar";

/// Files that are larger need other fields, which old programs don't know.
const LARGE: u64 = 0xFFFF_0000;

/// Something on the disk that gets into an archive
pub struct Item {
    pub path: PathBuf,
    /// The folders in the archive that it is in, and its name
    pub parts: Vec<String>,
    kind: ItemKind,
    size: u64,
    mode: u32,
    /// In seconds since 1970
    time: u64,
}

enum ItemKind {
    File,
    Folder,
    Link(String),
}

/// All that is in files and folders, which get other names. `skip` is not among them, even if it is
/// in one of these folders: the archive itself. Also returns how many things were left out.
pub fn items(
    all: &[(PathBuf, Vec<String>)],
    skip: &[&Path],
    job: &mut Job,
) -> Result<(Vec<Item>, u64)> {
    let id = |info: &fs::Metadata| (info.dev(), info.ino());
    let skip = skip.iter().filter_map(|p| p.metadata().ok());
    let skip: Vec<_> = skip.map(|i| id(&i)).collect();
    let mut left: Vec<_> = all.iter().rev().cloned().collect();
    let mut items = Vec::new();
    let mut left_out = 0;
    while let Some((path, parts)) = left.pop() {
        job.go_on(0)?;
        let info = path.symlink_metadata()?;
        if skip.contains(&id(&info)) {
            left_out += 1;
            continue;
        }
        let kind = match info.file_type() {
            t if t.is_file() => ItemKind::File,
            t if t.is_symlink() => {
                ItemKind::Link(fs::read_link(&path)?.to_string_lossy().into_owned())
            }
            t if t.is_dir() => ItemKind::Folder,
            // Nothing else can be in an archive in a way that is of any use.
            _ => {
                left_out += 1;
                continue;
            }
        };
        if matches!(kind, ItemKind::Folder) {
            let mut children: Vec<_> = fs::read_dir(&path)?.collect::<io::Result<_>>()?;
            children.sort_by_key(|c| std::cmp::Reverse(c.file_name()));
            left.extend(children.iter().map(|child| {
                let mut parts = parts.clone();
                parts.push(child.file_name().to_string_lossy().into_owned());
                (child.path(), parts)
            }));
        }
        let size = if info.is_file() { info.len() } else { 0 };
        job.expect(size);
        items.push(Item {
            path,
            parts,
            kind,
            size,
            mode: info.permissions().mode() & 0o777,
            time: u64::try_from(info.mtime()).unwrap_or(0),
        });
        if items.len() > MAX_ENTRIES {
            return Err(too_many());
        }
    }
    Ok((items, left_out))
}

/// Make an archive at `to`, where nothing may be yet.
pub fn create(paths: &[PathBuf], to: &Path, kind: &str, job: &mut Job) -> Result {
    if !matches!(kind, ZIP | TAR) {
        return Err(Trouble::unsupported(tr!(
            "Archives of this type can’t be created"
        )));
    }
    let mut file = File::create_new(to)?;
    let result = fill(paths, &mut file, to, kind, job);
    if result.is_err() {
        let _ = fs::remove_file(to);
    }
    result
}

fn fill(paths: &[PathBuf], file: &mut File, to: &Path, kind: &str, job: &mut Job) -> Result {
    let mut taken = HashSet::new();
    let mut all = Vec::new();
    for path in paths {
        let name = path
            .file_name()
            .ok_or_else(|| Trouble::new("unsupported"))?;
        // They can be from different folders.
        let name = name.to_string_lossy();
        let mut names = alternatives(&name, path.is_dir());
        let name = names.find(|n| taken.insert(n.to_lowercase()));
        let name = name.ok_or_else(|| Trouble::new("exists"))?;
        all.push((path.clone(), vec![name]));
    }
    let (items, _) = items(&all, &[to], job)?;
    match kind {
        ZIP => {
            let mut writer = ZipWriter::new(BufWriter::new(&mut *file));
            for item in &items {
                add_to_zip(&mut writer, item, job)?;
            }
            writer.finish()?.flush()?;
        }
        _ => {
            let packed = GzEncoder::new(BufWriter::new(&mut *file), Compression::default());
            let mut builder = tar::Builder::new(packed);
            for item in &items {
                add_to_tar(&mut builder, item, job)?;
            }
            builder.into_inner()?.finish()?.flush()?;
        }
    }
    file.sync_all()?;
    Ok(())
}

pub fn options(mode: u32, time: u64, size: u64) -> Result<FullFileOptions<'static, 'static>> {
    let mut options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .unix_permissions(mode)
        .large_file(size > LARGE);
    if let Some(time) = dos_time(time) {
        options = options.last_modified_time(time);
    }
    Ok(options.with_extended_timestamp(u32::try_from(time).ok(), None, None)?)
}

/// The time of the clock on the wall, which is all that old programs look at. It begins in 1980.
fn dos_time(time: u64) -> Option<DateTime> {
    let time = Timestamp::from_second(time.try_into().ok()?).ok()?;
    let time = time.to_zoned(TimeZone::system());
    let part = |part: i8| u8::try_from(part).ok();
    DateTime::from_date_and_time(
        time.year().try_into().ok()?,
        part(time.month())?,
        part(time.day())?,
        part(time.hour())?,
        part(time.minute())?,
        part(time.second())?,
    )
    .ok()
}

pub fn add_to_zip(writer: &mut ZipWriter<impl Write + Seek>, item: &Item, job: &mut Job) -> Result {
    let options = options(item.mode, item.time, item.size)?;
    let name = item.parts.join("/");
    match &item.kind {
        ItemKind::Folder => writer.add_directory(name, options)?,
        ItemKind::Link(target) => writer.add_symlink(name, target, options)?,
        ItemKind::File => {
            let file = File::open(&item.path)?;
            writer.start_file(name, options)?;
            copy(&mut BufReader::new(file), writer, job)?;
        }
    }
    Ok(())
}

fn add_to_tar(builder: &mut tar::Builder<impl Write>, item: &Item, job: &mut Job) -> Result {
    let mut header = tar::Header::new_gnu();
    header.set_mode(item.mode);
    header.set_mtime(item.time);
    // Who it belongs to here means nothing elsewhere.
    header.set_uid(0);
    header.set_gid(0);
    header.set_size(item.size);
    let name = item.parts.join("/");
    match &item.kind {
        ItemKind::Folder => {
            header.set_entry_type(tar::EntryType::Directory);
            builder.append_data(&mut header, format!("{name}/"), io::empty())?;
        }
        ItemKind::Link(target) => {
            header.set_entry_type(tar::EntryType::Symlink);
            builder.append_link(&mut header, name, target)?;
        }
        ItemKind::File => {
            let exact = Exact {
                source: BufReader::new(File::open(&item.path)?),
                left: item.size,
            };
            let source = Stoppable {
                source: exact,
                stop: job.stop.clone(),
            };
            let told = Told { source, job };
            builder.append_data(&mut header, name, told)?;
        }
    }
    Ok(())
}

/// Tells how far it is.
struct Told<'a, R> {
    source: R,
    job: &'a mut Job,
}

impl<R: Read> Read for Told<'_, R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let count = self.source.read(buffer)?;
        let result = self.job.go_on(count as u64);
        result.map_err(|_| io::Error::other("stopped"))?;
        Ok(count)
    }
}

/// As many bytes as were announced, even if the file has changed since then. Otherwise all that
/// comes after it would be lost.
struct Exact<R> {
    source: R,
    left: u64,
}

impl<R: Read> Read for Exact<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let most = usize::try_from(self.left).unwrap_or(usize::MAX);
        let most = most.min(buffer.len());
        let buffer = &mut buffer[..most];
        let mut count = self.source.read(buffer)?;
        if count == 0 {
            buffer.fill(0);
            count = most;
        }
        self.left -= count as u64;
        Ok(count)
    }
}

pub fn copy(from: &mut impl Read, to: &mut impl Write, job: &mut Job) -> Result {
    let mut buffer = vec![0; 128 * 1024];
    loop {
        let count = match from.read(&mut buffer) {
            Ok(0) => return Ok(()),
            Ok(count) => count,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e.into()),
        };
        to.write_all(&buffer[..count])?;
        job.go_on(count as u64)?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_that_change_while_they_are_read() {
        for data in ["hello", "hello, everyone"] {
            let source = data.as_bytes();
            let mut read = Vec::new();
            Exact { source, left: 8 }.read_to_end(&mut read).unwrap();
            assert_eq!(read.len(), 8);
            assert!(read.starts_with(b"hello"));
        }
    }
}
