//! The kinds of archives, and how to get at what is in them. All of them look the same from here:
//! a list of things with numbers, and their contents, in the order that they have in the archive.

use std::collections::{HashMap, VecDeque};
use std::fs::File;
use std::io::{self, BufRead, BufReader, Cursor, Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use bzip2::read::MultiBzDecoder;
use flate2::bufread::MultiGzDecoder;
use lzma_rust2::XzReader;
use ruzstd::decoding::{FrameDecoder, StreamingDecoder};
use sevenz_rust2::{ArchiveReader, EntryDecision, Password};
use zip::{CompressionMethod, ExtraField, ZipArchive, ZipReadOptions};

use crate::libarchive;
use crate::names::{self, parts_of};
use crate::trouble::{Result, Trouble};
use byo_kit::tr;

/// Nobody can do anything useful with more, and they take memory.
pub const MAX_ENTRIES: usize = 1_000_000;

/// How much memory a decoder may take, in KB
const MAX_MEMORY: u32 = 1 << 20;

/// In larger archives, times are only as exact as those of DOS.
const MAX_EXACT: usize = 20_000;

/// The target of a link is a path.
const MAX_TARGET: u64 = 4096;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Packed {
    No,
    Gzip,
    Bzip2,
    Xz,
    Zstd,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Format {
    Zip,
    SevenZip,
    Tar(Packed),
    /// A file that is only smaller, without a name or anything else
    Single(Packed),
    /// RAR and CAB, which only libarchive can read
    Other(&'static str),
}

#[derive(Debug, Clone, PartialEq)]
pub enum What {
    File,
    Folder,
    /// Where it leads to, if that isn't what is in it
    Link(Option<String>),
    /// The same file as another one in the archive
    Same(Vec<String>),
}

/// Something in an archive
#[derive(Debug, Clone, PartialEq)]
pub struct Raw {
    pub parts: Vec<String>,
    pub what: What,
    /// Not all archives say it.
    pub size: Option<u64>,
    /// In seconds since 1970
    pub time: Option<u64>,
    /// Who may read, change and run it, as Unix has it. 0 if the archive doesn't say it.
    pub mode: u32,
    pub is_locked: bool,
}

/// By number. `None` is what nobody should have: devices, or names that lead somewhere else. The
/// archive itself has no parts.
pub type Raws = Vec<Option<Raw>>;

pub type Each<'a> = dyn FnMut(usize, &mut dyn Read) -> Result + 'a;

impl Format {
    pub fn name(self) -> String {
        let packed = |p| match p {
            Packed::No => "",
            Packed::Gzip => "gzip",
            Packed::Bzip2 => "bzip2",
            Packed::Xz => "xz",
            Packed::Zstd => "Zstandard",
        };
        match self {
            Self::Zip => tr!("ZIP archive").to_owned(),
            Self::SevenZip => tr!("7z archive").to_owned(),
            Self::Tar(Packed::No) => tr!("tar archive").to_owned(),
            // Translators: {format} is how it is compressed, such as “gzip”
            Self::Tar(p) => tr!("tar archive, {format}", format = packed(p)),
            Self::Single(p) => tr!("Compressed with {format}", format = packed(p)),
            Self::Other(name) => tr!("{format} archive", format = name),
        }
    }

    /// What is in a file is more reliable than what it is called.
    pub fn of(path: &Path) -> Result<Self> {
        let mut start = Vec::new();
        File::open(path)?.take(512).read_to_end(&mut start)?;
        let packed = match &start[..] {
            s if s.starts_with(b"PK\x03\x04") || s.starts_with(b"PK\x05\x06") => {
                return Ok(Self::Zip);
            }
            s if s.starts_with(b"7z\xbc\xaf\x27\x1c") => return Ok(Self::SevenZip),
            s if s.starts_with(b"Rar!\x1a\x07") => return Ok(Self::Other("RAR")),
            s if s.starts_with(b"MSCF\0\0\0\0") => return Ok(Self::Other("CAB")),
            s if s.starts_with(b"\x1f\x8b") => Packed::Gzip,
            s if s.starts_with(b"BZh") => Packed::Bzip2,
            s if s.starts_with(b"\xfd7zXZ\0") => Packed::Xz,
            s if s.starts_with(b"\x28\xb5\x2f\xfd") => Packed::Zstd,
            _ => Packed::No,
        };
        if packed != Packed::No {
            let mut inside = Vec::new();
            unpack(path, packed, &Stop::default())?
                .take(512)
                .read_to_end(&mut inside)?;
            return Ok(match is_tar(&inside) {
                true => Self::Tar(packed),
                false => Self::Single(packed),
            });
        }
        if is_tar(&start) {
            return Ok(Self::Tar(Packed::No));
        }
        // It can come after something else, such as a program that extracts it.
        if ZipArchive::new(BufReader::new(File::open(path)?)).is_ok() {
            return Ok(Self::Zip);
        }
        Err(Trouble::unsupported(match start.is_empty() {
            true => tr!("This file is empty"),
            false => tr!("This type of archive isn’t supported"),
        }))
    }
}

/// Whether something begins as the header of a tar, which has a sum of its bytes
fn is_tar(start: &[u8]) -> bool {
    let Some(block) = start.first_chunk::<512>() else {
        return false;
    };
    let header = tar::Header::from_byte_slice(block);
    // The sum itself counts as spaces.
    let sum =
        |range: std::ops::Range<usize>| block[range].iter().map(|b| u32::from(*b)).sum::<u32>();
    let wanted = sum(0..148) + 8 * 32 + sum(156..512);
    header.cksum().is_ok_and(|c| c == wanted)
}

/// Whether nobody wants it any more
pub type Stop = Arc<AtomicBool>;

/// What takes long usually has something to read, so that is where it can be stopped.
pub struct Stoppable<R> {
    pub source: R,
    pub stop: Stop,
}

impl<R: Read> Read for Stoppable<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        match self.stop.load(Ordering::Relaxed) {
            true => Err(io::Error::other("stopped")),
            false => self.source.read(buffer),
        }
    }
}

impl<R: Seek> Seek for Stoppable<R> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.source.seek(to)
    }
}

/// Read a file as what it was before it was made smaller.
fn unpack(path: &Path, packed: Packed, stop: &Stop) -> io::Result<Box<dyn Read>> {
    let source = File::open(path)?;
    let stop = stop.clone();
    let file = BufReader::with_capacity(128 * 1024, Stoppable { source, stop });
    Ok(match packed {
        Packed::No => Box::new(file),
        Packed::Gzip => Box::new(MultiGzDecoder::new(file)),
        Packed::Bzip2 => Box::new(MultiBzDecoder::new(file)),
        Packed::Xz => Box::new(XzReader::new_mem_limit(file, true, MAX_MEMORY)),
        Packed::Zstd => Box::new(Frames::new(file)),
    })
}

type Start<R> = io::Chain<Cursor<[u8; 4]>, R>;

/// Zstandard, of which a file can have several parts after each other
struct Frames<R: Read> {
    source: Option<R>,
    frame: Option<StreamingDecoder<Start<R>, FrameDecoder>>,
}

impl<R: BufRead> Frames<R> {
    fn new(source: R) -> Self {
        Self {
            source: Some(source),
            frame: None,
        }
    }

    /// Returns whether there is another one.
    fn next(&mut self) -> io::Result<bool> {
        if let Some(frame) = self.frame.take() {
            self.source = Some(frame.into_inner().into_inner().1);
        }
        loop {
            let Some(source) = &mut self.source else {
                return Ok(false);
            };
            if source.fill_buf()?.is_empty() {
                return Ok(false);
            }
            let mut magic = [0; 4];
            source.read_exact(&mut magic)?;
            // Parts that say something for other programs
            if (0x184D_2A50..=0x184D_2A5F).contains(&u32::from_le_bytes(magic)) {
                let mut length = [0; 4];
                source.read_exact(&mut length)?;
                let length = u64::from(u32::from_le_bytes(length));
                io::copy(&mut source.take(length), &mut io::sink())?;
                continue;
            }
            let Some(source) = self.source.take() else {
                return Ok(false);
            };
            let frame = StreamingDecoder::new(Cursor::new(magic).chain(source));
            self.frame =
                Some(frame.map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?);
            return Ok(true);
        }
    }
}

impl<R: BufRead> Read for Frames<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if buffer.is_empty() {
            return Ok(0);
        }
        loop {
            if let Some(frame) = &mut self.frame {
                let count = frame.read(buffer)?;
                if count > 0 {
                    return Ok(count);
                }
            }
            if !self.next()? {
                return Ok(0);
            }
        }
    }
}

/// Everything in an archive. `password` is only needed if even the names are locked.
pub fn list(path: &Path, format: Format, password: Option<&str>, stop: &Stop) -> Result<Raws> {
    let raws = match format {
        Format::Zip => list_zip(&mut open_zip(path)?)?,
        Format::SevenZip => list_7z(path, password)?,
        Format::Tar(packed) => list_tar(unpack(path, packed, stop)?)?,
        Format::Single(packed) => vec![Some(single(path, packed))],
        Format::Other(name) => libarchive::list(path, name)?,
    };
    match raws.len() > MAX_ENTRIES {
        true => Err(too_many()),
        false => Ok(raws),
    }
}

pub fn too_many() -> Trouble {
    Trouble::unsupported(tr!("This archive contains too many files"))
}

/// Read what is in the files that are wanted, in whichever order is the fastest.
pub fn each(
    path: &Path,
    format: Format,
    password: Option<&str>,
    stop: &Stop,
    wanted: &dyn Fn(usize) -> bool,
    f: &mut Each,
) -> Result {
    match format {
        Format::Zip => each_zip(path, password, wanted, f),
        Format::SevenZip => each_7z(path, password, stop, wanted, f),
        Format::Tar(packed) => {
            let mut archive = tar::Archive::new(unpack(path, packed, stop)?);
            for (i, entry) in archive.entries()?.enumerate() {
                let mut entry = entry?;
                if wanted(i) {
                    f(i, &mut entry)?;
                }
            }
            Ok(())
        }
        Format::Single(packed) => match wanted(0) {
            true => f(0, &mut unpack(path, packed, stop)?),
            false => Ok(()),
        },
        Format::Other(_) => libarchive::each(path, wanted, f),
    }
}

/// Whether a password is the right one, as far as one can know without reading everything
pub fn check(path: &Path, format: Format, password: &str) -> Result {
    match format {
        Format::Zip => {
            let mut archive = open_zip(path)?;
            let mut locked = Vec::new();
            for i in 0..archive.len() {
                let entry = archive.by_index_data(i)?;
                if entry.encrypted() {
                    locked.push((entry.size(), i));
                }
            }
            // The old way of locking can only be checked by reading a whole file.
            let Some((_, smallest)) = locked.into_iter().min() else {
                return Ok(());
            };
            let result = with_zip_entry(&mut archive, smallest, Some(password), &mut |data| {
                io::copy(&mut data.take(16 << 20), &mut io::sink())?;
                Ok(())
            });
            result.map_err(as_wrong_password)
        }
        Format::SevenZip => {
            let mut archive =
                open_7z(path, Some(password), &Stop::default()).map_err(as_wrong_password)?;
            let result = archive.for_each_entries_with_decision(|_, data| {
                io::copy(&mut data.take(1 << 20), &mut io::sink())?;
                Ok(EntryDecision::Stop)
            });
            result.map_err(|e| as_wrong_password(e.into()))
        }
        _ => Ok(()),
    }
}

/// With a wrong password, what comes out makes no sense.
fn as_wrong_password(trouble: Trouble) -> Trouble {
    match trouble.word {
        "damaged" | "failed" => Trouble::wrong_password(),
        _ => trouble,
    }
}

// -- ZIP --------------------------------------------------------------------------

pub type Zip = ZipArchive<BufReader<File>>;

pub fn open_zip(path: &Path) -> Result<Zip> {
    let archive = ZipArchive::new(BufReader::new(File::open(path)?))?;
    match archive.len() > MAX_ENTRIES {
        true => Err(too_many()),
        false => Ok(archive),
    }
}

/// The names in it as they are written there, in letters that people can read
pub fn zip_names(archive: &Zip) -> Result<Vec<String>> {
    const IS_UTF8: u16 = 1 << 11;
    let mut unknown = Vec::new();
    for i in 0..archive.len() {
        let entry = archive.by_index_data(i)?;
        if entry.flags().as_u16() & IS_UTF8 == 0 {
            unknown.push(entry.name_raw().to_vec());
        }
    }
    let encoding = names::encoding_of(unknown.iter().map(|n| &**n));
    let mut all = Vec::with_capacity(archive.len());
    for i in 0..archive.len() {
        let entry = archive.by_index_data(i)?;
        let raw = entry.name_raw();
        all.push(match (std::str::from_utf8(raw), encoding) {
            (Ok(name), _) => name.to_owned(),
            (_, Some(encoding)) => encoding.decode_without_bom_handling(raw).0.into_owned(),
            _ => entry.name()?.into_owned(),
        });
    }
    Ok(all)
}

pub fn list_zip(archive: &mut Zip) -> Result<Raws> {
    // Those made by programs for DOS and Windows can have other lines between folders.
    const DOS: [zip::System; 2] = [zip::System::Dos, zip::System::WindowsNTFS];
    let names = zip_names(archive)?;
    let mut raws = Vec::with_capacity(names.len());
    for (i, name) in names.iter().enumerate() {
        let entry = archive.by_index_data(i)?;
        let has_backslashes = DOS.contains(&entry.system());
        let mode = entry.unix_mode().unwrap_or(0);
        let kind = mode & 0o170_000;
        // Devices and so on
        let is_special = !matches!(kind, 0 | 0o100_000 | 0o040_000 | 0o120_000);
        let Some(parts) = parts_of(name, has_backslashes).filter(|_| !is_special) else {
            raws.push(None);
            continue;
        };
        let what = match () {
            () if entry.is_symlink() => What::Link(None),
            () if entry.is_dir() || has_backslashes && name.ends_with('\\') => What::Folder,
            () => What::File,
        };
        let mut raw = Raw {
            parts,
            what,
            size: Some(entry.size()),
            time: zip_time(&entry),
            mode: mode & 0o777,
            is_locked: entry.encrypted(),
        };
        drop(entry);
        // A better time is next to the file itself, which takes a while to read.
        if names.len() <= MAX_EXACT
            && let Ok(entry) = archive.by_index_raw(i)
        {
            raw.time = exact_time(entry.extra_data_fields()).or(raw.time);
        }
        raws.push(Some(raw));
    }
    Ok(raws)
}

fn zip_time(entry: &zip::read::ZipFileEntry<'_>) -> Option<u64> {
    let time = entry.last_modified()?;
    // It is that of wherever the archive was made, and nobody knows where that was.
    let time = jiff::civil::DateTime::new(
        time.year().try_into().ok()?,
        time.month().try_into().ok()?,
        time.day().try_into().ok()?,
        time.hour().try_into().ok()?,
        time.minute().try_into().ok()?,
        time.second().try_into().ok()?,
        0,
    );
    let time = time.ok()?.to_zoned(jiff::tz::TimeZone::system()).ok()?;
    time.timestamp().as_second().try_into().ok()
}

/// The time as Unix has it, if it is there
fn exact_time<'a>(fields: impl Iterator<Item = &'a ExtraField>) -> Option<u64> {
    let mut times = fields.filter_map(|field| match field {
        ExtraField::ExtendedTimestamp(time) => time.mod_time().map(u64::from),
        _ => None,
    });
    times.next()
}

fn with_zip_entry(
    archive: &mut Zip,
    index: usize,
    password: Option<&str>,
    f: &mut dyn FnMut(&mut dyn Read) -> Result,
) -> Result {
    let entry = archive.by_index_data(index)?;
    let (is_locked, method, crc) = (entry.encrypted(), entry.compression(), entry.crc32());
    drop(entry);
    if is_locked && password.is_none() {
        return Err(Trouble::locked());
    }
    // The crate can only do this with a library in C.
    if method == CompressionMethod::ZSTD && !is_locked {
        let raw = archive.by_index_raw(index)?;
        let source = Frames::new(BufReader::new(raw));
        return f(&mut Checked {
            source,
            sum: crc32fast::Hasher::new(),
            wanted: crc,
        });
    }
    let password = password.filter(|_| is_locked).map(str::as_bytes);
    let options = ZipReadOptions::new().password(password);
    f(&mut archive.by_index_with_options(index, options)?)
}

/// Finds out at the end whether everything was right.
struct Checked<R> {
    source: R,
    sum: crc32fast::Hasher,
    wanted: u32,
}

impl<R: Read> Read for Checked<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let count = self.source.read(buffer)?;
        self.sum.update(&buffer[..count]);
        if count == 0 && !buffer.is_empty() && self.sum.clone().finalize() != self.wanted {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(count)
    }
}

fn each_zip(
    path: &Path,
    password: Option<&str>,
    wanted: &dyn Fn(usize) -> bool,
    f: &mut Each,
) -> Result {
    let mut archive = open_zip(path)?;
    for i in (0..archive.len()).filter(|i| wanted(*i)) {
        with_zip_entry(&mut archive, i, password, &mut |data| f(i, data))?;
    }
    Ok(())
}

// -- 7z ---------------------------------------------------------------------------

type SevenZip = ArchiveReader<BufReader<Stoppable<File>>>;

fn open_7z(path: &Path, password: Option<&str>, stop: &Stop) -> Result<SevenZip> {
    let has_password = password.is_some();
    let password = password.map_or_else(Password::empty, Password::new);
    let source = File::open(path)?;
    let stop = stop.clone();
    let file = BufReader::new(Stoppable { source, stop });
    ArchiveReader::new(file, password).map_err(|e| match Trouble::from(e) {
        // It takes none for a wrong one.
        e if e.word == "login" && !has_password => Trouble::locked(),
        e => e,
    })
}

fn list_7z(path: &Path, password: Option<&str>) -> Result<Raws> {
    let reader = open_7z(path, password, &Stop::default())?;
    let archive = reader.archive();
    let raw = |(i, entry): (usize, &sevenz_rust2::ArchiveEntry)| {
        if entry.is_anti_item {
            return None;
        }
        // Programs for Unix put the mode there.
        let attributes = entry.windows_attributes;
        let has_mode = entry.has_windows_attributes && attributes & 0x8000 != 0;
        let mode = if has_mode { attributes >> 16 } else { 0 };
        let what = match mode & 0o170_000 {
            0o120_000 => What::Link(None),
            _ if entry.is_directory => What::Folder,
            0 | 0o100_000 => What::File,
            _ => return None,
        };
        // In steps of 100 ns since 1601
        let time = u64::from(entry.last_modified_date()) / 10_000_000;
        let time = time.checked_sub(11_644_473_600);
        Some(Raw {
            parts: parts_of(&entry.name, false)?,
            what,
            size: Some(entry.size),
            time: time.filter(|_| entry.has_last_modified_date),
            mode: mode & 0o777,
            is_locked: archive.is_file_encrypted(i),
        })
    };
    Ok(archive.files.iter().enumerate().map(raw).collect())
}

fn each_7z(
    path: &Path,
    password: Option<&str>,
    stop: &Stop,
    wanted: &dyn Fn(usize) -> bool,
    f: &mut Each,
) -> Result {
    let mut reader = open_7z(path, password, stop)?;
    // They come in another order, those with nothing in them at the end.
    let mut numbers: HashMap<String, VecDeque<usize>> = HashMap::new();
    let mut left = 0;
    for (i, entry) in reader.archive().files.iter().enumerate() {
        numbers.entry(entry.name.clone()).or_default().push_back(i);
        left += usize::from(wanted(i));
        if wanted(i) && password.is_none() && reader.archive().is_file_encrypted(i) {
            return Err(Trouble::locked());
        }
    }
    if left == 0 {
        return Ok(());
    }
    let mut trouble = None;
    reader.for_each_entries_with_decision(|entry, data| {
        let number = numbers.get_mut(&entry.name).and_then(VecDeque::pop_front);
        if let Some(number) = number.filter(|n| wanted(*n)) {
            left -= 1;
            if let Err(e) = f(number, data) {
                trouble = Some(e);
                return Ok(EntryDecision::Stop);
            }
        }
        Ok(match left {
            0 => EntryDecision::Stop,
            _ => EntryDecision::Continue,
        })
    })?;
    trouble.map_or(Ok(()), Err)
}

// -- tar --------------------------------------------------------------------------

fn list_tar(source: impl Read) -> Result<Raws> {
    let mut archive = tar::Archive::new(source);
    let mut raws = Vec::new();
    for entry in archive.entries()? {
        let entry = entry?;
        if raws.len() > MAX_ENTRIES {
            return Err(too_many());
        }
        raws.push(tar_entry(&entry));
    }
    Ok(raws)
}

fn tar_entry(entry: &tar::Entry<'_, impl Read>) -> Option<Raw> {
    let header = entry.header();
    let kind = header.entry_type();
    let target = || {
        let target = entry.link_name_bytes()?;
        Some(String::from_utf8_lossy(&target).into_owned())
    };
    let what = match () {
        () if kind.is_dir() => What::Folder,
        () if kind.is_symlink() => What::Link(Some(target()?)),
        () if kind.is_hard_link() => What::Same(parts_of(&target()?, false)?),
        () if kind.is_file() || kind.is_contiguous() || kind.is_gnu_sparse() => What::File,
        () => return None,
    };
    let name = entry.path_bytes();
    let name = match std::str::from_utf8(&name) {
        Ok(name) => name.to_owned(),
        // There is nothing that says what it is in, and one name is little to guess from.
        Err(_) => String::from_utf8_lossy(&name).into_owned(),
    };
    Some(Raw {
        parts: parts_of(&name, false)?,
        what,
        size: Some(entry.size()),
        // Some programs leave it out.
        time: header.mtime().ok().filter(|t| *t > 0),
        mode: header.mode().unwrap_or(0) & 0o777,
        is_locked: false,
    })
}

// -- Files that are only smaller --------------------------------------------------

fn single(path: &Path, packed: Packed) -> Raw {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let end = match packed {
        Packed::Gzip => ".gz",
        Packed::Bzip2 => ".bz2",
        Packed::Xz => ".xz",
        Packed::Zstd => ".zst",
        Packed::No => "",
    };
    let short = match name.len().checked_sub(end.len()) {
        Some(at) if at > 0 && name.is_char_boundary(at) => {
            let (start, rest) = name.split_at(at);
            rest.eq_ignore_ascii_case(end).then_some(start)
        }
        _ => None,
    };
    // It can't have the name of the archive, as it could be mistaken for that.
    let name = short.map_or_else(|| format!("{name} content"), str::to_owned);
    let time = path.metadata().and_then(|i| i.modified()).ok();
    let time = time.and_then(|t| t.duration_since(std::time::SystemTime::UNIX_EPOCH).ok());
    Raw {
        parts: vec![name],
        what: What::File,
        size: None,
        time: time.map(|t| t.as_secs()),
        mode: 0,
        is_locked: false,
    }
}

/// Where a link leads to that has that as its content
pub fn read_target(data: &mut dyn Read) -> Result<String> {
    let mut target = Vec::new();
    data.take(MAX_TARGET).read_to_end(&mut target)?;
    Ok(String::from_utf8_lossy(&target).into_owned())
}
