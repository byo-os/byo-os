//! Disks and what is on them, whichever system says so.

use byo_kit::{tr, trc, trn};
/// Partitions begin and end at multiples of this, as everywhere today.
pub const MIB: u64 = 1 << 20;
#[cfg(test)]
pub const GIB: u64 = 1 << 30;

/// Less than this between partitions isn't worth showing.
const LEAST_FREE: u64 = 4 * MIB;

/// A Master Boot Record can't say more.
pub const MBR_END: u64 = (1 << 32) * 512;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scheme {
    Gpt,
    Mbr,
}

impl Scheme {
    pub const ALL: [Self; 2] = [Self::Gpt, Self::Mbr];

    pub fn name(self) -> &'static str {
        match self {
            Self::Gpt => "gpt",
            Self::Mbr => "mbr",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Gpt => tr!("GUID Partition Map"),
            Self::Mbr => tr!("Master Boot Record"),
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.name() == name)
    }
}

/// A file system that can be made
#[derive(Debug, PartialEq, Eq)]
pub struct Format {
    pub name: &'static str,
    pub label: &'static str,
    /// How many bytes its name can have
    pub longest: usize,
    /// The smallest and largest volume
    pub least: u64,
    pub most: u64,
    /// Whether it also works with a Master Boot Record
    pub is_for_mbr: bool,
}

const fn format(name: &'static str, label: &'static str, longest: usize, least: u64) -> Format {
    Format {
        name,
        label,
        longest,
        least,
        most: u64::MAX,
        is_for_mbr: true,
    }
}

pub static FORMATS: [Format; 8] = [
    format("ext4", "ext4", 16, 16 * MIB),
    format("btrfs", "Btrfs", 255, 256 * MIB),
    format("xfs", "XFS", 12, 300 * MIB),
    Format {
        is_for_mbr: false,
        ..format("apfs", "APFS", 255, 64 * MIB)
    },
    Format {
        is_for_mbr: false,
        ..format("hfsplus", "Mac OS Extended (Journaled)", 255, 64 * MIB)
    },
    format("exfat", "exFAT", 11, 16 * MIB),
    Format {
        most: MBR_END,
        ..format("vfat", "FAT32", 11, 40 * MIB)
    },
    format("ntfs", "NTFS", 32, 16 * MIB),
];

pub fn format_of(name: &str) -> Option<&'static Format> {
    FORMATS.iter().find(|f| f.name == name)
}

/// What to call a file system, also one that we can't make
pub fn label_of(format: &str) -> &str {
    match (format_of(format), format) {
        (Some(format), _) => format.label,
        (_, "iso9660") => "ISO 9660",
        (_, "udf") => "UDF",
        (_, "squashfs") => "SquashFS",
        (_, "f2fs") => "F2FS",
        (_, "swap") => tr!("Swap"),
        (_, "crypto_LUKS") => "LUKS",
        (_, "BitLocker") => "BitLocker",
        (_, "LVM2_member") => "LVM",
        (_, "linux_raid_member") => "RAID",
        (_, "zfs_member") => "ZFS",
        _ => format,
    }
}

impl Format {
    /// The name as this file system keeps it, or what is wrong with it
    pub fn check_name(&self, name: &str) -> Result<String, String> {
        let name = name.trim();
        if name.len() > self.longest {
            let what = trn!(
                "Names on {format} can have up to {count} character.",
                "Names on {format} can have up to {count} characters.",
                self.longest,
                format = self.label
            );
            return Err(what);
        }
        let is_fat = matches!(self.name, "vfat" | "exfat");
        let is_bad = |c: &char| {
            c.is_control()
                || matches!(c, '/' | ':')
                || is_fat && (!c.is_ascii() || "\"*<>?\\|+,.;=[]".contains(*c))
        };
        if let Some(bad) = name.chars().find(is_bad) {
            let bad = if bad.is_control() { ' ' } else { bad };
            return Err(tr!(
                "Names on {format} can’t contain “{character}”.",
                format = self.label,
                character = bad
            ));
        }
        // Programs could take it for something else than a name.
        if name.starts_with(['-', '%']) {
            return Err(tr!("Names can’t start with “-” or “%”.").to_owned());
        }
        Ok(match self.name {
            "vfat" => name.to_uppercase(),
            _ => name.to_owned(),
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Lock {
    /// It isn't encrypted, or nobody has to do anything about that.
    #[default]
    None,
    Locked,
    Unlocked,
}

/// A partition, or a volume in one, or one on a disk without partitions
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Volume {
    /// What the system calls the partition
    pub id: String,
    /// The same for what has the file system. That is something else if it is encrypted.
    pub inner: String,
    pub device: String,
    /// Where it is on the disk, in bytes. Of a volume in a container, only the size is known.
    pub offset: u64,
    pub size: u64,
    pub name: String,
    /// Of the file system, as in [`FORMATS`], or something else
    pub format: String,
    /// What to call it if it has no name, and no file system that says more
    pub kind: String,
    /// Of the partition, and of what is in it
    pub uuid: String,
    pub content_uuid: String,
    pub mounts: Vec<String>,
    /// Only known while it is mounted
    pub used: Option<u64>,
    pub lock: Lock,
    /// What uses it, if not a file system: swap, LVM, …
    pub taken: Taken,
    /// The system needs it.
    pub is_system: bool,
    pub is_partition: bool,
    /// Something that nobody chooses, such as the EFI partition
    pub is_minor: bool,
    /// The container that it is in
    pub container: Option<String>,
    pub can_mount: bool,
    pub can_check: bool,
    pub can_repair: bool,
    pub can_rename: bool,
    pub can_shrink: bool,
    pub can_grow: bool,
}

impl Volume {
    pub fn is_mounted(&self) -> bool {
        !self.mounts.is_empty()
    }

    pub fn title(&self) -> &str {
        match (&*self.name, &*self.kind) {
            // Translators: The name of a volume without one
            ("", "") => trc!("disk", "Untitled"),
            ("", kind) => kind,
            (name, _) => name,
        }
    }

    pub fn end(&self) -> u64 {
        self.offset.saturating_add(self.size)
    }

    /// The least that everything in it needs, with some space to work with. `None` if nobody knows.
    pub fn least(&self) -> Option<u64> {
        let used = self.used?;
        let format = format_of(&self.format).map_or(16 * MIB, |f| f.least);
        let least = used.saturating_add(used / 10).saturating_add(128 * MIB);
        Some(align_up(least.max(format)))
    }
}

/// What uses a volume, if not a file system
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Taken {
    #[default]
    No,
    Swap,
    Pool,
    Group,
    Raid,
    Btrfs,
    Device,
}

impl Taken {
    /// For `select` in texts
    pub fn key(self) -> &'static str {
        match self {
            Self::No => "",
            Self::Swap => "swap",
            Self::Pool => "pool",
            Self::Group => "group",
            Self::Raid => "raid",
            Self::Btrfs => "btrfs",
            Self::Device => "device",
        }
    }

    /// Why nothing can be done with a volume of this name
    pub fn problem(self, name: &str) -> String {
        // Translators: a partition is a part of something else, which uses it
        tr!(
            "“{name}” is in use by {by, select, swap {the system as swap space} pool {a ZFS pool} group {a volume group} raid {a RAID} btrfs {a Btrfs file system on several disks} other {another device}}.",
            name,
            by = self.key()
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, PartialOrd, Ord)]
pub enum Place {
    #[default]
    Internal,
    External,
    Image,
    /// Made of others, such as LVM and RAID
    Virtual,
}

impl Place {
    pub fn label(self) -> &'static str {
        match self {
            // Translators: A heading above disks in the computer
            Self::Internal => tr!("Internal"),
            Self::External => trc!("disk", "External"),
            Self::Image => tr!("Disk Images"),
            // Translators: A heading above disks that are made of others, such as with RAID
            Self::Virtual => tr!("Virtual"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Health {
    #[default]
    Unknown,
    Good,
    Failing,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Disk {
    pub id: String,
    pub device: String,
    /// The vendor and model, or the name of an image
    pub name: String,
    pub serial: String,
    pub size: u64,
    pub bus: String,
    pub place: Place,
    pub is_solid: Option<bool>,
    pub is_read_only: bool,
    pub can_eject: bool,
    pub scheme: Option<Scheme>,
    /// It has partitions in a partition, which nobody can add others to here.
    pub has_extended: bool,
    pub health: Health,
    /// What else there is to know: labels and values
    pub facts: Vec<(String, String)>,
    /// The file that it is, if any
    pub image: String,
    /// The system runs from it.
    pub is_system: bool,
    pub volumes: Vec<Volume>,
}

/// A piece of a disk
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Part<'a> {
    Volume(&'a Volume),
    Free { offset: u64, size: u64 },
}

impl Part<'_> {
    pub fn size(&self) -> u64 {
        match self {
            Self::Volume(volume) => volume.size,
            Self::Free { size, .. } => *size,
        }
    }
}

pub fn align_up(bytes: u64) -> u64 {
    bytes.div_ceil(MIB).saturating_mul(MIB)
}

pub fn align_down(bytes: u64) -> u64 {
    bytes / MIB * MIB
}

impl Disk {
    pub fn title(&self) -> &str {
        match &*self.name {
            "" => tr!("Disk"),
            name => name,
        }
    }

    pub fn volume(&self, id: &str) -> Option<&Volume> {
        self.volumes.iter().find(|v| v.id == id)
    }

    /// What isn't in something else, in order
    pub fn partitions(&self) -> Vec<&Volume> {
        let mut all: Vec<_> = self
            .volumes
            .iter()
            .filter(|v| v.container.is_none())
            .collect();
        all.sort_by_key(|v| v.offset);
        all
    }

    /// How far partitions can go
    pub fn end(&self) -> u64 {
        // The end of the disk has a copy of the table.
        let end = align_down(self.size.saturating_sub(MIB));
        match self.scheme {
            Some(Scheme::Mbr) => end.min(MBR_END),
            _ => end,
        }
    }

    /// All of it, with the free space between
    pub fn parts(&self) -> Vec<Part<'_>> {
        let mut parts = Vec::new();
        let mut at = MIB;
        let gap = |from: u64, to: u64| {
            let (offset, end) = (align_up(from), align_down(to));
            let size = end.saturating_sub(offset);
            let is_free = self.scheme.is_some() && size >= LEAST_FREE;
            is_free.then_some(Part::Free { offset, size })
        };
        for volume in self.partitions() {
            parts.extend(gap(at, volume.offset));
            parts.push(Part::Volume(volume));
            at = at.max(volume.end());
        }
        parts.extend(gap(at, self.end()));
        parts
    }

    /// The free space right after a partition
    pub fn free_after(&self, volume: &Volume) -> u64 {
        let parts = self.parts();
        let at = parts
            .iter()
            .position(|p| matches!(p, Part::Volume(v) if v.id == volume.id));
        match at.and_then(|at| parts.get(at + 1)) {
            Some(Part::Free { size, .. }) => *size,
            _ => 0,
        }
    }

    /// Whether this is still the same disk. Devices can get the name of another one that was removed.
    pub fn is_same_drive(&self, other: &Self) -> bool {
        let what = |d: &Self| (d.id.clone(), d.device.clone(), d.serial.clone());
        what(self) == what(other)
            && (&self.name, self.size, self.place, &self.image)
                == (&other.name, other.size, other.place, &other.image)
    }

    /// Whether the same is on it as well: partitions in the same places with the same content. What is mounted
    /// or unlocked doesn't matter.
    pub fn is_unchanged(&self, other: &Self) -> bool {
        let same = |(a, b): (&Volume, &Volume)| {
            (&a.id, &a.device, &a.uuid, &a.content_uuid, &a.container)
                == (&b.id, &b.device, &b.uuid, &b.content_uuid, &b.container)
                && (a.offset, a.size) == (b.offset, b.size)
        };
        self.is_same_drive(other)
            && self.scheme == other.scheme
            && self.volumes.len() == other.volumes.len()
            && self.volumes.iter().zip(&other.volumes).all(same)
    }
}

/// What this system can do
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Abilities {
    pub formats: Vec<&'static Format>,
    /// Checks and changes of size work while a volume is mounted.
    pub is_live: bool,
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn volume(id: &str, offset: u64, size: u64) -> Volume {
        Volume {
            id: id.into(),
            inner: id.into(),
            device: format!("/dev/{id}"),
            offset: offset * GIB,
            size: size * GIB,
            name: format!("Name {id}"),
            format: "ext4".into(),
            uuid: format!("part-{id}"),
            content_uuid: format!("fs-{id}"),
            is_partition: true,
            can_mount: true,
            can_check: true,
            can_repair: true,
            can_rename: true,
            can_shrink: true,
            can_grow: true,
            ..Volume::default()
        }
    }

    /// 100 GiB with 10 free, 20 for `b1`, 30 free, 10 for `b2`, and the rest free
    pub fn disk() -> Disk {
        Disk {
            id: "b".into(),
            device: "/dev/b".into(),
            name: "Example Stick".into(),
            serial: "S1".into(),
            size: 100 * GIB,
            bus: "USB".into(),
            place: Place::External,
            can_eject: true,
            scheme: Some(Scheme::Gpt),
            volumes: vec![volume("b2", 60, 10), volume("b1", 10, 20)],
            ..Disk::default()
        }
    }

    #[test]
    fn free_space() {
        let mut disk = disk();
        let of = |disk: &Disk| -> Vec<(bool, u64)> {
            let part = |p: &Part| (matches!(p, Part::Free { .. }), p.size() / GIB);
            disk.parts().iter().map(part).collect()
        };
        // The table needs a bit at both ends.
        let all = [(true, 9), (false, 20), (true, 30), (false, 10), (true, 29)];
        assert_eq!(of(&disk), all);
        assert_eq!(disk.free_after(&disk.volumes[1]), 30 * GIB);
        // Something in a container has no place of its own.
        disk.volumes[0].container = Some("b1".into());
        assert_eq!(of(&disk), [(true, 9), (false, 20), (true, 69)]);
        disk.scheme = None;
        disk.volumes.clear();
        assert_eq!(of(&disk), []);
        disk.scheme = Some(Scheme::Mbr);
        disk.size = 4 * MBR_END;
        assert_eq!(disk.end(), MBR_END);
    }

    #[test]
    fn the_same_disk() {
        let disk = disk();
        let changed = |f: fn(&mut Disk)| {
            let mut other = disk.clone();
            f(&mut other);
            other
        };
        let is_same = |f| disk.is_unchanged(&changed(f));
        assert!(is_same(|d| d.volumes[0].mounts.push("/mnt".into())));
        assert!(is_same(|d| d.volumes[0].lock = Lock::Unlocked));
        assert!(!is_same(|d| d.serial = "S2".into()));
        assert!(!is_same(|d| d.size += 512));
        assert!(!is_same(|d| d.device = "/dev/c".into()));
        assert!(!is_same(|d| d.volumes[0].content_uuid = "other".into()));
        assert!(!is_same(|d| d.volumes[0].size -= MIB));
        assert!(!is_same(|d| drop(d.volumes.pop())));
        assert!(!is_same(|d| d.scheme = None));
        assert!(disk.is_same_drive(&changed(|d| d.volumes.clear())));
    }

    #[test]
    fn names_of_volumes() {
        let of = |format, name| format_of(format).unwrap().check_name(name);
        assert_eq!(of("vfat", " stick "), Ok("STICK".into()));
        assert_eq!(of("ext4", "Ärger"), Ok("Ärger".into()));
        assert_eq!(of("ext4", ""), Ok(String::new()));
        assert!(of("vfat", "much too long").is_err());
        assert!(of("exfat", "ä").is_err());
        assert!(of("exfat", "a.b").is_err());
        assert!(of("apfs", "a/b").is_err());
        assert!(of("apfs", "%noformat%").is_err());
        assert!(of("ext4", "-L").is_err());
    }

    #[test]
    fn how_small() {
        let mut one = volume("a", 1, 20);
        assert_eq!(one.least(), None);
        one.used = Some(10 * GIB);
        let least = one.least().unwrap();
        assert!(least > 11 * GIB && least < 12 * GIB, "{least}");
        assert_eq!(least % MIB, 0);
    }
}
