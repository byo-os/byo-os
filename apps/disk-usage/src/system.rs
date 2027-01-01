//! What is different from system to system: which volumes there are, and which folders only look as if they were
//! something of their own.

use std::collections::HashSet;
use std::fs::Metadata;
use std::io;
use std::path::{Path, PathBuf};

use byo_kit::tr;
use sysinfo::{DiskRefreshKind, Disks};

use crate::facts;

#[derive(Debug, Clone, PartialEq)]
pub struct Volume {
    pub name: String,
    pub path: PathBuf,
    pub total: u64,
    pub available: u64,
    pub is_removable: bool,
}

impl Volume {
    pub fn used(&self) -> u64 {
        self.total.saturating_sub(self.available)
    }
}

/// A disk that doesn't answer can take forever, so this belongs into a thread.
pub fn volumes() -> Vec<Volume> {
    let what = DiskRefreshKind::nothing().with_storage();
    let disks = Disks::new_with_refreshed_list_specifics(what);
    let all = disks.list().iter().map(|disk| {
        let device = disk.name().to_string_lossy().into_owned();
        let volume = Volume {
            name: name_of(disk.mount_point(), &device),
            path: disk.mount_point().to_owned(),
            total: disk.total_space(),
            available: disk.available_space(),
            is_removable: disk.is_removable(),
        };
        // What Windows has here is only what people call it, which several can share.
        let is_place = cfg!(windows);
        let device = if is_place {
            volume.path.display().to_string()
        } else {
            device
        };
        (device, volume)
    });
    choose(all.collect())
}

/// One for each device, as the same one can be at several places
fn choose(mut all: Vec<(String, Volume)>) -> Vec<Volume> {
    // The shortest path is the one that people know.
    all.sort_by(|(_, a), (_, b)| {
        let length = |v: &Volume| v.path.as_os_str().len();
        length(a).cmp(&length(b)).then_with(|| a.path.cmp(&b.path))
    });
    let mut seen = HashSet::new();
    let is_own = |v: &Volume| {
        let part = [
            "/System/Volumes",
            "/boot",
            "/snap",
            "/var/snap",
            "/etc",
            "/run/credentials",
        ];
        v.total > 0 && !part.iter().any(|p| v.path.starts_with(p))
    };
    all.retain(|(device, v)| is_own(v) && seen.insert((device.clone(), v.total)));
    all.into_iter().map(|(_, volume)| volume).collect()
}

/// What people call a volume
fn name_of(path: &Path, device: &str) -> String {
    if cfg!(target_os = "macos") && !device.is_empty() {
        return device.to_owned();
    }
    if cfg!(windows) {
        let letter = path.display().to_string();
        let name = Some(device).filter(|d| !d.is_empty());
        let name = name.unwrap_or(tr!("Local Disk"));
        return format!("{name} ({})", letter.trim_end_matches('\\'));
    }
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
    name.unwrap_or_else(|| "System".to_owned())
}

/// Where a scan goes, and where it doesn't
pub struct Rules {
    /// Those that belong to the volume where it began
    devices: Vec<u64>,
    /// It goes to other volumes, too.
    crosses: bool,
    /// Those that aren't on any disk
    unreal: HashSet<PathBuf>,
}

/// What to do with a folder
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Read,
    Elsewhere,
    Twice,
    Cloud,
}

/// On a Mac, the system and what people have are two volumes that look like one: `/Users` is on the second, and
/// all of that is in this folder, too.
const DATA: &str = "/System/Volumes/Data";

impl Rules {
    pub fn new(root: &Path, crosses: bool) -> io::Result<Self> {
        let device = device_of(root)?;
        let mut devices = vec![device];
        if cfg!(target_os = "macos") {
            let both = ["/", DATA].map(|p| device_of(Path::new(p)));
            let both: Vec<u64> = both.into_iter().flatten().collect();
            if both.contains(&device) {
                devices = both;
            }
        }
        Ok(Self {
            devices,
            crosses,
            unreal: if crosses { unreal() } else { HashSet::new() },
        })
    }

    /// Whether to look into the folder `name` in `parent`
    pub fn judge(&self, parent: &Path, name: &[u8], info: &Metadata, device: u64) -> Verdict {
        if is_in_cloud(info) {
            return Verdict::Cloud;
        }
        let path = || parent.join(facts::name(name));
        if cfg!(target_os = "macos") && name == b"Data" && path() == Path::new(DATA) {
            return Verdict::Twice;
        }
        match self.devices.contains(&device) {
            true => Verdict::Read,
            false if self.crosses && !self.unreal.contains(&path()) => Verdict::Read,
            false => Verdict::Elsewhere,
        }
    }
}

fn device_of(path: &Path) -> io::Result<u64> {
    Ok(facts::facts(&std::fs::metadata(path)?, b"").device)
}

/// A folder whose content would be downloaded by looking into it
#[cfg(target_os = "macos")]
fn is_in_cloud(info: &Metadata) -> bool {
    use std::os::macos::fs::MetadataExt as _;
    const DATALESS: u32 = 0x4000_0000;
    info.st_flags() & DATALESS != 0
}

#[cfg(windows)]
use facts::is_far as is_in_cloud;

#[cfg(not(any(target_os = "macos", windows)))]
fn is_in_cloud(_: &Metadata) -> bool {
    false
}

#[cfg(target_os = "macos")]
fn unreal() -> HashSet<PathBuf> {
    // Backups of all volumes would be there as well.
    [
        "/dev",
        "/Volumes/.timemachine",
        "/Volumes/com.apple.TimeMachine.localsnapshots",
    ]
    .map(PathBuf::from)
    .into()
}

#[cfg(not(target_os = "macos"))]
fn unreal() -> HashSet<PathBuf> {
    let mounts = std::fs::read_to_string("/proc/self/mounts").unwrap_or_default();
    unreal_in(&mounts)
}

/// Those in `/proc/self/mounts` that only show what the system knows
#[cfg_attr(target_os = "macos", allow(dead_code))]
fn unreal_in(mounts: &str) -> HashSet<PathBuf> {
    const KINDS: [&str; 20] = [
        "autofs",
        "binfmt_misc",
        "bpf",
        "cgroup",
        "cgroup2",
        "configfs",
        "debugfs",
        "devpts",
        "devtmpfs",
        "efivarfs",
        "fuse.gvfsd-fuse",
        "fuse.portal",
        "fusectl",
        "hugetlbfs",
        "mqueue",
        "nsfs",
        "proc",
        "pstore",
        "sysfs",
        "tracefs",
    ];
    let mounts = mounts.lines().filter_map(|line| {
        let mut parts = line.split(' ').skip(1);
        let (path, kind) = (parts.next()?, parts.next()?);
        KINDS.contains(&kind).then(|| unescape(path))
    });
    mounts.collect()
}

/// Spaces and so on are written as `\040` there.
fn unescape(path: &str) -> PathBuf {
    let mut bytes = Vec::new();
    let mut rest = path.as_bytes();
    while let Some((first, after)) = rest.split_first() {
        let code = after.get(..3).filter(|_| *first == b'\\');
        let code = code.and_then(|c| std::str::from_utf8(c).ok());
        let code = code.and_then(|c| u8::from_str_radix(c, 8).ok());
        rest = if code.is_some() { &after[3..] } else { after };
        bytes.push(code.unwrap_or(*first));
    }
    facts::name(&bytes).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_on_no_disk() {
        let mounts = "proc /proc proc rw 0 0\n/dev/sda1 / ext4 rw 0 0\n\
                      x /mnt/a\\040b fusectl rw 0 0\ntmpfs /tmp tmpfs rw 0 0\nbroken\n";
        let found = unreal_in(mounts);
        assert_eq!(found, ["/proc", "/mnt/a b"].map(PathBuf::from).into());
    }

    #[test]
    fn each_volume_once() {
        let volume = |device: &str, path: &str, total| {
            let volume = Volume {
                name: name_of(Path::new(path), ""),
                path: path.into(),
                total,
                available: 10,
                is_removable: false,
            };
            (device.to_owned(), volume)
        };
        let all = choose(vec![
            volume("/dev/sda2", "/var/lib/docker", 100),
            volume("/dev/sda2", "/", 100),
            volume("/dev/sda1", "/boot/efi", 5),
            volume("/dev/sdb1", "/media/Stick", 50),
            volume("none", "/sys/x", 0),
        ]);
        let names: Vec<_> = all.iter().map(|v| (&*v.name, v.used())).collect();
        assert_eq!(names, [("System", 90), ("Stick", 40)]);
    }

    #[test]
    fn other_volumes() {
        let root = std::env::temp_dir();
        let info = std::fs::metadata(&root).unwrap();
        let device = device_of(&root).unwrap();
        let mut rules = Rules::new(&root, false).unwrap();
        assert_eq!(
            rules.judge(Path::new("/x"), b"a", &info, device),
            Verdict::Read
        );
        rules.devices = vec![device + 1];
        assert_eq!(
            rules.judge(Path::new("/x"), b"a", &info, device),
            Verdict::Elsewhere
        );
        rules.crosses = true;
        rules.unreal = ["/x/b"].map(PathBuf::from).into();
        assert_eq!(
            rules.judge(Path::new("/x"), b"a", &info, device),
            Verdict::Read
        );
        assert_eq!(
            rules.judge(Path::new("/x"), b"b", &info, device),
            Verdict::Elsewhere
        );
    }
}
