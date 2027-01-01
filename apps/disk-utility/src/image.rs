//! Disk images: every byte of a disk in a file, as `.img` and `.iso` files are.

use std::fs::{File, OpenOptions};
use std::io::{ErrorKind, Read, Seek, SeekFrom, Write};
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use byo_kit::formats;
use byo_kit::tr;

use crate::model::Disk;
use crate::work::{Outcome, Tell};

/// How much is copied at once
const BLOCK: usize = 4 << 20;
/// How often to say how far it is
const OFTEN: Duration = Duration::from_millis(250);

/// An image can't be read from the disk that it is written to, or the other way around.
pub fn check_place(path: &Path, disk: &Disk) -> Result<(), String> {
    let folder = path.parent().unwrap_or(path);
    let folder = folder.canonicalize().unwrap_or_else(|_| folder.into());
    let mut mounts = disk.volumes.iter().flat_map(|v| &v.mounts);
    match mounts.any(|mount| mount != "/" && folder.starts_with(mount)) {
        true => Err(tr!(
            "The disk image can’t be on “{disk}” itself. Choose a file on another disk.",
            disk = disk.title()
        )),
        false => Ok(()),
    }
}

/// What a file begins with if it has to be extracted first
const COMPRESSED: [&[u8]; 6] = [
    &[0x1f, 0x8b],
    &[0xfd, b'7', b'z', b'X', b'Z'],
    b"BZh",
    &[0x28, 0xb5, 0x2f, 0xfd],
    b"PK\x03\x04",
    &[b'7', b'z', 0xbc, 0xaf],
];

/// Other kinds of images, which have more in them than the bytes of a disk
const SPECIAL: [(&[u8], &str); 5] = [
    (b"QFI\xfb", "QEMU"),
    (b"KDMV", "VMware"),
    (b"vhdxfile", "Hyper-V"),
    (b"conectix", "Virtual PC"),
    (b"<<< ", "VirtualBox"),
];

/// An image that can be written to a disk as it is, and how large it is
pub fn open(path: &Path) -> Result<(File, u64), String> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let cant = |e: std::io::Error| match e.kind() {
        ErrorKind::NotFound => tr!("“{name}” no longer exists.", name),
        ErrorKind::PermissionDenied => tr!("You don’t have permission to open “{name}”.", name),
        _ => tr!("“{name}” couldn’t be read: {error}", name, error = e),
    };
    // Opening something else than a file could wait forever.
    if !path.metadata().map_err(cant)?.is_file() {
        return Err(tr!("“{name}” isn’t a file.", name));
    }
    let mut file = File::open(path).map_err(cant)?;
    let size = file.metadata().map_err(cant)?.len();
    if size == 0 {
        return Err(tr!("“{name}” is empty.", name));
    }
    let mut start = Vec::new();
    (&mut file).take(8).read_to_end(&mut start).map_err(cant)?;
    if COMPRESSED.iter().any(|c| start.starts_with(c)) {
        return Err(tr!(
            "“{name}” is compressed. Extract it first, then restore the image.",
            name
        ));
    }
    if let Some((_, whose)) = SPECIAL.iter().find(|(s, _)| start.starts_with(s)) {
        return Err(tr!(
            "“{name}” is a virtual disk of {program}. Only raw images can be restored, such as .iso and .img files.",
            name,
            program = whose
        ));
    }
    // Images of macOS say what they are at the end.
    if size >= 512 {
        let mut end = [0; 4];
        file.seek(SeekFrom::End(-512)).map_err(cant)?;
        file.read_exact(&mut end).map_err(cant)?;
        if &end == b"koly" {
            return Err(tr!(
                "“{name}” is an Apple disk image. Only raw images can be restored, such as .iso and .img files.",
                name
            ));
        }
    }
    file.seek(SeekFrom::Start(0)).map_err(cant)?;
    Ok((file, size))
}

/// Copy so many bytes. Each block goes to `put`. Returns whether nobody has stopped it.
fn pump(
    from: &mut dyn Read,
    size: u64,
    tell: &Tell,
    mut put: impl FnMut(&[u8]) -> Result<(), String>,
) -> Result<bool, String> {
    let mut block = vec![0; BLOCK];
    let mut done = 0;
    let mut said = Instant::now();
    tell.copied(0, size);
    while done < size {
        if tell.is_stopped() {
            return Ok(false);
        }
        let most = usize::try_from(size - done).unwrap_or(BLOCK).min(BLOCK);
        let block = &mut block[..most];
        // Devices only take whole blocks, so none may be short.
        from.read_exact(block).map_err(|e| match e.kind() {
            ErrorKind::UnexpectedEof => tr!(
                "Reading ended after {done} of {total}.",
                done = formats::bytes(done),
                total = formats::bytes(size)
            ),
            _ => tr!(
                "Reading failed after {done}: {error}",
                done = formats::bytes(done),
                error = e
            ),
        })?;
        put(block)?;
        done += most as u64;
        if said.elapsed() >= OFTEN || done == size {
            said = Instant::now();
            tell.copied(done, size);
        }
    }
    Ok(true)
}

fn write_error(e: &std::io::Error) -> String {
    match e.kind() {
        ErrorKind::StorageFull => {
            tr!("There isn’t enough free space for the disk image.").to_owned()
        }
        _ => tr!("Writing failed: {error}", error = e),
    }
}

/// From a file to a disk
pub fn copy(
    from: &mut dyn Read,
    to: &mut dyn Write,
    size: u64,
    tell: &Tell,
) -> Result<bool, String> {
    pump(from, size, tell, |block| {
        to.write_all(block).map_err(|e| write_error(&e))
    })
}

/// Goes away again unless it is complete
struct Unfinished(Option<PathBuf>);

impl Drop for Unfinished {
    fn drop(&mut self) {
        if let Some(path) = &self.0 {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// From a disk to a file, which only has its name once it is complete. Whoever has chosen the name was asked already
/// whether to replace another one.
pub fn save(from: &mut dyn Read, path: &Path, size: u64, tell: &Tell) -> Result<Outcome, String> {
    let mut name = path.file_name().unwrap_or_default().to_owned();
    name.push(format!(".{}.part", std::process::id()));
    let part = path.with_file_name(name);
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        // All files of everyone can be in it.
        .mode(0o600)
        .open(&part)
        .map_err(|e| write_error(&e))?;
    let mut unfinished = Unfinished(Some(part.clone()));
    let is_done = pump(from, size, tell, |block| {
        // What is empty needs no space in the file.
        let result = match block.iter().all(|b| *b == 0) {
            true => file.seek_relative(block.len() as i64),
            false => file.write_all(block),
        };
        result.map_err(|e| write_error(&e))
    })?;
    if !is_done {
        return Ok(Outcome::Stopped);
    }
    let end = file.set_len(size).and_then(|()| file.sync_all());
    end.and_then(|()| std::fs::rename(&part, path))
        .map_err(|e| write_error(&e))?;
    unfinished.0 = None;
    Ok(Outcome::Done)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::work::tests::quiet;

    /// A folder of its own for each test
    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let name = format!("byo-disk-utility-{name}-{}", std::process::id());
            let path = std::env::temp_dir().join(name);
            std::fs::create_dir_all(&path).unwrap();
            Self(path.canonicalize().unwrap())
        }

        fn count(&self) -> usize {
            std::fs::read_dir(&self.0).unwrap().count()
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn saving_and_opening() {
        let folder = Folder::new("save");
        let path = folder.0.join("a.img");
        let mut data = vec![0; BLOCK + 1000];
        data[BLOCK + 5] = 7;
        let size = data.len() as u64;
        let saved = save(&mut &data[..], &path, size, &quiet());
        assert_eq!(saved, Ok(Outcome::Done));
        assert_eq!(std::fs::read(&path).unwrap(), data);
        let (mut file, found) = open(&path).unwrap();
        assert_eq!(found, size);
        let mut to = Vec::new();
        assert_eq!(copy(&mut file, &mut to, size, &quiet()), Ok(true));
        assert_eq!(to, data);
        // A disk that ends too early leaves nothing behind, and the old one stays.
        assert!(save(&mut &data[..], &path, size + 1, &quiet()).is_err());
        assert_eq!(folder.count(), 1);
        assert_eq!(std::fs::read(&path).unwrap(), data);
    }

    #[test]
    fn what_is_no_image() {
        let folder = Folder::new("open");
        let is = |data: &[u8]| {
            let path = folder.0.join("b.img");
            std::fs::write(&path, data).unwrap();
            open(&path).map(|(_, size)| size)
        };
        assert_eq!(is(b"anything"), Ok(8));
        assert!(is(b"").unwrap_err().contains("empty"));
        assert!(is(b"\x1f\x8b\x08").unwrap_err().contains("compressed"));
        assert!(is(b"QFI\xfb1").unwrap_err().contains("QEMU"));
        let mut dmg = vec![1; 1024];
        dmg[512..516].copy_from_slice(b"koly");
        assert!(is(&dmg).unwrap_err().contains("Apple"));
        assert!(open(&folder.0).unwrap_err().contains("isn’t a file"));
        assert!(open(&folder.0.join("c")).is_err());
    }

    #[test]
    fn not_onto_itself() {
        let folder = Folder::new("place");
        let mut disk = crate::model::tests::disk();
        let path = folder.0.join("a.img");
        assert_eq!(check_place(&path, &disk), Ok(()));
        let mount = folder.0.to_string_lossy().into_owned();
        disk.volumes[0].mounts.push(mount);
        assert!(check_place(&path, &disk).is_err());
    }
}
