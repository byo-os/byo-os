//! Finds disks by their ID, never by where they were. The folder of a disk that isn't connected can be there as well, and a
//! backup into it would fill the disk of the system.

use std::path::{Path, PathBuf};

/// A disk that is mounted
#[derive(Debug, Clone, PartialEq)]
pub struct Disk {
    pub id: String,
    pub name: String,
    pub path: PathBuf,
}

/// Where these are that people connect
#[cfg(any(target_os = "linux", test))]
const OUTSIDE: [&str; 3] = ["/media/", "/run/media/", "/mnt/"];

/// Paths in `mountinfo` have `\040` instead of a space, and so on.
#[cfg(any(target_os = "linux", test))]
fn unescape(text: &str) -> PathBuf {
    use std::os::unix::ffi::OsStringExt as _;
    let mut bytes = Vec::new();
    let mut rest = text.as_bytes();
    while let Some((first, after)) = rest.split_first() {
        let code = (*first == b'\\')
            .then(|| std::str::from_utf8(after.get(..3)?).ok())
            .flatten()
            .and_then(|c| u8::from_str_radix(c, 8).ok());
        rest = if code.is_some() { &after[3..] } else { after };
        bytes.push(code.unwrap_or(*first));
    }
    std::ffi::OsString::from_vec(bytes).into()
}

/// What is mounted, with the device that it is from
#[cfg(any(target_os = "linux", test))]
fn mounts(text: &str) -> Vec<(String, PathBuf)> {
    let one = |line: &str| {
        let (start, end) = line.split_once(" - ")?;
        let root = start.split(' ').nth(3)?;
        let path = start.split(' ').nth(4)?;
        let device = end.split(' ').nth(1)?;
        // Only a folder of a disk that is there twice says nothing about the disk. Btrfs has names for its parts.
        let is_whole = root == "/" || end.starts_with("btrfs ");
        (is_whole && device.starts_with("/dev/")).then(|| (device.to_owned(), unescape(path)))
    };
    text.lines().filter_map(one).collect()
}

#[cfg(target_os = "linux")]
fn all() -> Vec<Disk> {
    let text = std::fs::read_to_string("/proc/self/mountinfo").unwrap_or_default();
    let ids = std::fs::read_dir("/dev/disk/by-uuid");
    let ids: Vec<(PathBuf, String)> = ids
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let id = e.file_name().into_string().ok()?;
            Some((e.path().canonicalize().ok()?, id))
        })
        .collect();
    let disks = mounts(&text).into_iter().filter_map(|(device, path)| {
        let device = Path::new(&device).canonicalize().ok()?;
        let (_, id) = ids.iter().find(|(d, _)| *d == device)?;
        Some(Disk {
            id: id.clone(),
            name: name_of(&path),
            path,
        })
    });
    disks.collect()
}

/// The text of a key in a property list, which is all that we need from there
#[cfg(any(target_os = "macos", test))]
fn value_in(plist: &str, key: &str) -> Option<String> {
    let (_, rest) = plist.split_once(&format!("<key>{key}</key>"))?;
    let rest = rest.trim_start().strip_prefix("<string>")?;
    let (value, _) = rest.split_once("</string>")?;
    Some(value.to_owned())
}

// Sandboxed systems cannot enumerate arbitrary mounted volumes.
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn all() -> Vec<Disk> {
    Vec::new()
}

#[cfg(target_os = "macos")]
fn all() -> Vec<Disk> {
    let folders = std::fs::read_dir("/Volumes")
        .into_iter()
        .flatten()
        .flatten();
    let disks = folders.filter_map(|e| {
        let path = e.path();
        // The disk of the system is only a link here.
        if !e.file_type().ok()?.is_dir() {
            return None;
        }
        let mut command = std::process::Command::new("/usr/sbin/diskutil");
        command.args(["info", "-plist"]).arg(&path);
        let info = byo_kit::programs::ask(&mut command, std::time::Duration::from_secs(10))?;
        // Without this, it would be about the disk that an empty folder is on.
        if value_in(&info, "MountPoint")? != path.to_str()? {
            return None;
        }
        Some(Disk {
            id: value_in(&info, "VolumeUUID")?,
            name: name_of(&path),
            path,
        })
    });
    disks.collect()
}

fn name_of(path: &Path) -> String {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
    name.unwrap_or_else(|| "Disk".into())
}

/// Where the disk with this ID is now, if it is connected
pub fn find(id: &str) -> Option<PathBuf> {
    let disk = all().into_iter().find(|d| !id.is_empty() && d.id == id)?;
    Some(disk.path)
}

/// Those that someone can have backups on: not the one that the system or the home folder is on
pub fn candidates() -> Vec<Disk> {
    let mut disks = all();
    #[cfg(target_os = "linux")]
    disks.retain(|d| {
        OUTSIDE
            .iter()
            .any(|o| d.path.to_string_lossy().starts_with(o))
    });
    let mut ids = std::collections::BTreeSet::new();
    disks.retain(|d| ids.insert(d.id.clone()));
    disks
}

/// The disk that a path is on, if it is one that people connect, and what comes after its folder
pub fn of(path: &Path) -> Option<(Disk, PathBuf)> {
    candidates().into_iter().find_map(|disk| {
        let rest = path.strip_prefix(&disk.path).ok()?.to_owned();
        Some((disk, rest))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_mounted() {
        let text = "36 35 98:0 / /run/media/ana/My\\040Disk rw,noatime master:1 - ext4 /dev/sdb1 rw\n\
                    37 35 98:0 /sub /mnt/part rw - ext4 /dev/sdb1 rw\n\
                    38 35 0:5 / /proc rw - proc proc rw\n\
                    39 35 0:6 /@home /home rw - btrfs /dev/sda2 rw\n\
                    broken";
        let all = mounts(text);
        assert_eq!(all.len(), 2);
        assert_eq!(
            all[0],
            ("/dev/sdb1".into(), "/run/media/ana/My Disk".into())
        );
        assert_eq!(unescape("a\\0"), PathBuf::from("a\\0"));
        assert!(OUTSIDE.iter().any(|o| all[0].1.starts_with(o)));
    }

    #[test]
    fn property_lists() {
        let text =
            "<dict><key>A</key><true/>\n<key>VolumeUUID</key>\n\t<string>12-3</string></dict>";
        assert_eq!(value_in(text, "VolumeUUID").as_deref(), Some("12-3"));
        assert_eq!(value_in(text, "A"), None);
    }

    #[test]
    fn a_disk_that_is_not_there() {
        assert_eq!(find(""), None);
        assert_eq!(find("no-such-disk"), None);
    }
}
