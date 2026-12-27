//! What Linux itself says about disks: which of them the system runs from, and which are parts of something else. UDisks doesn't
//! say that, and nothing may be erased by mistake.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Around {
    /// The names of all devices that the system is on, such as `nvme0n1p2`, `nvme0n1` and `dm-0`
    pub system: HashSet<String>,
    /// It is known where the system is. Otherwise, all disks that are built in could be it.
    pub is_known: bool,
    /// Those that LVM, RAID and so on have open
    pub held: HashSet<String>,
    /// How many bytes are used, by where something is mounted
    pub used: HashMap<String, u64>,
}

/// Without what is there, the system doesn't work, or someone would lose what they are doing.
const NEEDED: [&str; 14] = [
    "/boot", "/efi", "/usr", "/var", "/home", "/root", "/nix", "/gnu", "/etc", "/opt", "/sysroot",
    "/srv", "/tmp", "/ostree",
];

/// Where systems have the medium that they were started from, if that isn't an installed one
const LIVE: [&str; 5] = [
    "/cdrom",
    "/run/live/medium",
    "/run/initramfs/live",
    "/run/archiso/bootmnt",
    "/iso",
];

fn is_below(point: &str, folder: &str) -> bool {
    let rest = point.strip_prefix(folder);
    rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// Something that is mounted: where, as which kind, and what of
#[derive(Debug, PartialEq)]
struct Mount {
    point: String,
    /// Major and minor number
    number: String,
    kind: String,
    source: String,
}

/// `\040` is a space, and so on.
fn plain(text: &str) -> String {
    let mut out = Vec::new();
    let mut rest = text.as_bytes();
    while let Some((first, after)) = rest.split_first() {
        let code = after.get(..3).filter(|_| *first == b'\\');
        let code = code.and_then(|c| u8::from_str_radix(std::str::from_utf8(c).ok()?, 8).ok());
        rest = if code.is_some() { &after[3..] } else { after };
        out.push(code.unwrap_or(*first));
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `/proc/self/mountinfo`
fn mounts(text: &str) -> Vec<Mount> {
    let line = |line: &str| {
        let (start, end) = line.split_once(" - ")?;
        let start: Vec<_> = start.split(' ').collect();
        let mut end = end.split(' ');
        Some(Mount {
            number: (*start.get(2)?).to_owned(),
            point: plain(start.get(4)?),
            kind: end.next()?.to_owned(),
            source: plain(end.next()?),
        })
    };
    text.lines().filter_map(line).collect()
}

fn name_of(path: &Path) -> Option<String> {
    Some(path.file_name()?.to_string_lossy().into_owned())
}

/// The folders where the kernel says it
struct Kernel {
    sys: PathBuf,
    dev: PathBuf,
}

impl Kernel {
    /// The device that something is mounted from
    fn device(&self, mount: &Mount) -> Option<String> {
        // Btrfs has numbers of its own, which aren't there.
        let number = self.sys.join("dev/block").join(&mount.number);
        if let Ok(path) = number.canonicalize() {
            return name_of(&path);
        }
        let name = mount.source.strip_prefix("/dev/")?;
        name_of(&self.dev.join(name).canonicalize().ok()?)
    }

    fn list(&self, name: &str, what: &str) -> Vec<String> {
        let folder = self.sys.join("class/block").join(name).join(what);
        let all = std::fs::read_dir(folder).into_iter().flatten().flatten();
        all.map(|e| e.file_name().to_string_lossy().into_owned())
            .collect()
    }

    /// What a device is on: the disk of a partition, and all that something is made of
    fn below(&self, name: &str) -> Vec<String> {
        let mut all = self.list(name, "slaves");
        let folder = self.sys.join("class/block").join(name);
        if folder.join("partition").exists()
            && let Ok(path) = folder.canonicalize()
        {
            all.extend(path.parent().and_then(name_of));
        }
        all
    }

    fn all_below(&self, from: impl IntoIterator<Item = String>) -> HashSet<String> {
        let mut found = HashSet::new();
        let mut next: Vec<String> = from.into_iter().collect();
        while let Some(name) = next.pop() {
            if found.insert(name.clone()) {
                next.extend(self.below(&name));
            }
        }
        found
    }

    fn held(&self) -> HashSet<String> {
        let all = std::fs::read_dir(self.sys.join("class/block"));
        let all = all.into_iter().flatten().flatten();
        all.map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|name| !self.list(name, "holders").is_empty())
            .collect()
    }
}

fn look(kernel: &Kernel, mountinfo: &str, home: &str) -> Around {
    let mounts = mounts(mountinfo);
    let is_needed = |m: &&Mount| {
        let point = &*m.point;
        point == "/"
            || NEEDED.iter().chain(&LIVE).any(|n| is_below(point, n))
            || is_below(home, point)
    };
    let devices = mounts.iter().filter(is_needed);
    let devices: Vec<_> = devices.filter_map(|m| kernel.device(m)).collect();
    // The last one that is mounted there counts.
    let root = mounts.iter().rev().find(|m| m.point == "/");
    let is_live = root.is_some_and(|r| matches!(&*r.kind, "overlay" | "tmpfs" | "rootfs"));
    let mut live = mounts
        .iter()
        .filter(|m| LIVE.iter().any(|l| is_below(&m.point, l)));
    let is_known = match is_live {
        true => live.any(|m| kernel.device(m).is_some()),
        false => root.is_some_and(|r| kernel.device(r).is_some()),
    };
    Around {
        system: kernel.all_below(devices),
        is_known,
        held: kernel.held(),
        used: HashMap::new(),
    }
}

/// How it is now. `mounted` is where to look how full it is.
pub fn now(mounted: impl IntoIterator<Item = String>) -> Around {
    let kernel = Kernel {
        sys: "/sys".into(),
        dev: "/dev".into(),
    };
    let mountinfo = std::fs::read("/proc/self/mountinfo").unwrap_or_default();
    let home = byo_kit::folders::home();
    let text = String::from_utf8_lossy(&mountinfo);
    let mut around = look(&kernel, &text, &home.to_string_lossy());
    let used = mounted.into_iter();
    around.used = used
        .filter_map(|m| used_at(&m).map(|used| (m, used)))
        .collect();
    around
}

/// How many bytes are used on what is mounted somewhere
pub fn used_at(path: &str) -> Option<u64> {
    let all = rustix::fs::statvfs(path).ok()?;
    let used = all.f_blocks.checked_sub(all.f_bfree)?;
    Some(used.saturating_mul(all.f_frsize))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_of_mounts() {
        let text = "29 1 0:26 /root / rw,relatime shared:1 - btrfs /dev/nvme0n1p3 rw\n\
                    90 29 8:17 / /run/media/ana/My\\040Stick rw - vfat /dev/sdb1 rw\nnonsense";
        let all = mounts(text);
        assert_eq!(all.len(), 2);
        assert_eq!((&*all[0].point, &*all[0].source), ("/", "/dev/nvme0n1p3"));
        assert_eq!(all[1].point, "/run/media/ana/My Stick");
        assert_eq!((&*all[1].number, &*all[1].kind), ("8:17", "vfat"));
    }

    #[test]
    fn folders_below_others() {
        assert!(is_below("/boot/efi", "/boot"));
        assert!(is_below("/boot", "/boot"));
        assert!(!is_below("/bootstrap", "/boot"));
    }

    /// The root is on LVM on a LUKS partition, as `/sys` has it.
    #[test]
    fn everything_below_the_system() {
        use std::os::unix::fs::symlink;
        let name = format!("byo-disk-utility-sys-{}", std::process::id());
        let top = std::env::temp_dir().join(name);
        let devices = top.join("sys/devices");
        let (class, numbers) = (top.join("sys/class/block"), top.join("sys/dev/block"));
        let make = |path: &str| std::fs::create_dir_all(devices.join(path)).unwrap();
        for folder in [&devices, &class, &numbers, &top.join("dev")] {
            std::fs::create_dir_all(folder).unwrap();
        }
        make("sda/sda1");
        make("sda/sda2/holders/dm-0");
        make("sdb/sdb1");
        make("dm-0/slaves/sda2");
        make("dm-0/holders/dm-1");
        make("dm-1/slaves/dm-0");
        for path in ["sda/sda1", "sda/sda2", "sdb/sdb1"] {
            std::fs::write(devices.join(path).join("partition"), "1").unwrap();
        }
        for path in [
            "sda", "sda/sda1", "sda/sda2", "sdb", "sdb/sdb1", "dm-0", "dm-1",
        ] {
            let name = path.rsplit('/').next().unwrap();
            symlink(devices.join(path), class.join(name)).unwrap();
        }
        symlink(devices.join("dm-1"), numbers.join("254:1")).unwrap();
        symlink(devices.join("sdb/sdb1"), numbers.join("8:17")).unwrap();
        let kernel = Kernel {
            sys: top.join("sys"),
            dev: top.join("dev"),
        };
        let root = "29 1 254:1 / / rw - ext4 /dev/mapper/root rw\n";
        let stick = "30 1 8:17 / /media/stick rw - vfat /dev/sdb1 rw\n";
        let names = |all: &[&str]| all.iter().map(|n| (*n).to_owned()).collect::<HashSet<_>>();
        let found = look(&kernel, &format!("{root}{stick}"), "/home/ana");
        assert!(found.is_known);
        assert_eq!(found.system, names(&["dm-1", "dm-0", "sda2", "sda"]));
        assert_eq!(found.held, names(&["sda2", "dm-0"]));
        // Someone's home folder is on the stick.
        let found = look(&kernel, &format!("{root}{stick}"), "/media/stick/ana");
        assert!(found.system.contains("sdb"));
        // Nobody knows what this is.
        let found = look(&kernel, "29 1 0:26 / / rw - zfs pool/root rw", "/home/ana");
        assert!(!found.is_known);
        // Started from a stick
        let live =
            "29 1 0:26 / / rw - overlay overlay rw\n30 1 8:17 / /cdrom rw - vfat /dev/sdb1 rw";
        let found = look(&kernel, live, "/home/ubuntu");
        assert!(found.is_known);
        assert_eq!(found.system, names(&["sdb1", "sdb"]));
        let _ = std::fs::remove_dir_all(&top);
    }
}
