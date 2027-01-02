//! The disks of this computer, as `lsblk` describes them, and where a system could go on them. Nothing here changes anything.

use byo_kit::tr;
use std::process::Command;
use std::time::Duration;

use byo_kit::{plain, programs};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// How much space a system needs: what is installed, and some for updates and files of people
pub const LEAST: u64 = 24 * GIB;
pub const GIB: u64 = 1 << 30;
pub const MIB: u64 = 1 << 20;

/// The type of an EFI system partition
pub const ESP: &str = "c12a7328-f81f-11d2-ba4b-00a0c93ec93b";
/// The one that GRUB needs on a disk with GPT if the computer has no UEFI
pub const BIOS_BOOT: &str = "21686148-6449-6e6f-744e-656564454649";

/// What is on a partition
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Part {
    pub path: String,
    pub start: u64,
    pub size: u64,
    /// A file system or so, such as `ext4` or `crypto_LUKS`
    pub format: String,
    pub label: String,
    /// The GUID of what it is for
    pub kind: String,
    /// Something in it is used right now.
    pub is_used: bool,
    /// Someone has opened it, such as in Files or Disk Utility, which doesn't keep anyone from installing. It is unmounted then.
    #[serde(default)]
    pub is_open: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Disk {
    pub path: String,
    pub model: String,
    pub serial: String,
    pub size: u64,
    /// `gpt`, `dos`, or nothing
    pub table: String,
    pub is_removable: bool,
    pub is_read_only: bool,
    pub is_used: bool,
    pub parts: Vec<Part>,
}

/// A part of a disk that belongs to no partition, in bytes
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Gap {
    pub start: u64,
    pub size: u64,
}

impl Disk {
    /// What to call it, such as `Samsung SSD 980`
    pub fn name(&self) -> &str {
        match self.model.as_str() {
            "" if self.is_removable => tr!("External disk"),
            "" => tr!("Disk"),
            model => model,
        }
    }

    /// Why nothing can be installed there at all
    pub fn problem(&self) -> Option<&'static str> {
        if self.is_read_only {
            return Some("Read-only");
        }
        if self.is_used {
            // Translators: Why a disk can’t be chosen
            return Some(tr!("In use"));
        }
        (self.size < LEAST).then_some(tr!("Too small"))
    }

    /// The largest space without a partition, if it is large enough. New partitions are only made in a GPT.
    pub fn gap(&self) -> Option<Gap> {
        if self.table != "gpt" {
            return None;
        }
        // GPT has copies of itself at both ends.
        let (first, end) = (MIB, self.size.saturating_sub(MIB));
        let mut all: Vec<(u64, u64)> = self.parts.iter().map(|p| (p.start, p.size)).collect();
        all.sort_unstable();
        all.push((end, 0));
        let mut at = first;
        let mut best: Option<Gap> = None;
        for (start, size) in all {
            let from = at.next_multiple_of(MIB);
            // Down to a whole one as well
            let size_of_gap = start.saturating_sub(from) / MIB * MIB;
            if size_of_gap > best.map_or(0, |b| b.size) {
                let size = size_of_gap;
                best = Some(Gap { start: from, size });
            }
            at = at.max(start.saturating_add(size));
        }
        best.filter(|gap| gap.size >= LEAST)
    }

    pub fn esp(&self) -> Option<&Part> {
        let is_esp = |p: &&Part| p.kind == ESP && p.format == "vfat" && p.size >= 64 * MIB;
        self.parts.iter().find(is_esp)
    }

    pub fn has_bios_boot(&self) -> bool {
        self.parts.iter().any(|p| p.kind == BIOS_BOOT)
    }
}

fn text(of: &Value, name: &str) -> String {
    // Older versions write numbers as text.
    let value = match &of[name] {
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        _ => String::new(),
    };
    // A label can be anything that someone has written there.
    plain::line(&value, 80)
}

fn number(of: &Value, name: &str) -> u64 {
    text(of, name).parse().unwrap_or(0)
}

fn is(of: &Value, name: &str) -> bool {
    of[name].as_bool().unwrap_or(text(of, name) == "1")
}

fn children(of: &Value) -> impl Iterator<Item = &Value> {
    of["children"].as_array().into_iter().flatten()
}

fn mounts(of: &Value) -> impl Iterator<Item = &str> {
    let places = of["mountpoints"].as_array().into_iter().flatten();
    places.filter_map(Value::as_str).filter(|p| !p.is_empty())
}

/// Where volumes are that people open. Everything else belongs to the system.
fn is_for_people(mount: &str) -> bool {
    ["/run/media/", "/media/"]
        .iter()
        .any(|f| mount.starts_with(f))
}

/// Whether the system uses it, or something in it such as an unlocked volume: it is mounted, or is swap
fn is_used(of: &Value) -> bool {
    mounts(of).any(|m| !is_for_people(m)) || children(of).any(is_used)
}

/// Something that isn't a partition itself, such as a part of a RAID, also counts as used: whoever has it may write to it.
fn has_owner(of: &Value) -> bool {
    children(of).any(|c| text(c, "type") != "part")
}

/// From what `lsblk --json` writes
pub fn read(json: &str) -> Result<Vec<Disk>, String> {
    let all: Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let all = all["blockdevices"].as_array().ok_or("lsblk has no list")?;
    // If they weren't in their disks, all of those would seem to be empty and unused.
    if all.iter().any(|d| text(d, "type") == "part") {
        return Err("lsblk doesn’t say which disks the partitions are on".to_owned());
    }
    let is_disk = |d: &&Value| {
        let path = text(d, "path");
        let is_odd = ["/dev/zram", "/dev/ram", "/dev/nbd", "/dev/fd"];
        text(d, "type") == "disk" && !is_odd.iter().any(|o| path.starts_with(o))
    };
    let disk = |d: &Value| {
        let sector = 512;
        let parts = children(d).filter(|c| text(c, "type") == "part");
        let part = |p: &Value| Part {
            path: text(p, "path"),
            start: number(p, "start") * sector,
            size: number(p, "size"),
            format: text(p, "fstype"),
            label: text(p, "label"),
            kind: text(p, "parttype").to_lowercase(),
            is_used: is_used(p) || has_owner(p),
            is_open: mounts(p).any(is_for_people),
        };
        let parts: Vec<Part> = parts.map(part).collect();
        Disk {
            path: text(d, "path"),
            model: text(d, "model"),
            serial: text(d, "serial"),
            size: number(d, "size"),
            table: text(d, "pttype"),
            is_removable: is(d, "rm") || is(d, "hotplug"),
            is_read_only: is(d, "ro"),
            // Only partitions are unmounted, so one without them, such as some sticks, can't be used while someone has it open.
            is_used: is_used(d)
                || has_owner(d)
                || mounts(d).next().is_some()
                || parts.iter().any(|p| p.is_used),
            parts,
        }
    };
    let all = all.iter().filter(is_disk).map(disk);
    Ok(all.filter(|d| d.size > 0).collect())
}

/// Ask the system. The ones at the front are those that someone most likely wants.
pub fn list() -> Result<Vec<Disk>, String> {
    // Partitions are only in their disks if there is a NAME, or if one asks for it. Otherwise they come after them.
    let columns = "NAME,PATH,TYPE,SIZE,START,MODEL,SERIAL,RO,RM,HOTPLUG,PTTYPE,PARTTYPE,FSTYPE,LABEL,MOUNTPOINTS";
    let mut command = Command::new("lsblk");
    command.args(["--json", "--tree", "--bytes", "--output", columns]);
    let done = programs::run(&mut command, Duration::from_secs(20));
    let done = done.map_err(|e| format!("lsblk can’t be started: {e}"))?;
    if !done.is_right() {
        return Err(format!("lsblk failed: {}", done.text().trim()));
    }
    let mut all = read(&done.text())?;
    all.sort_by_key(|d| (d.problem().is_some(), d.is_removable));
    Ok(all)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub const LSBLK: &str = r#"{"blockdevices": [
      {"path":"/dev/loop0","type":"loop","size":3000000000,"ro":true,"mountpoints":["/run/rootfsbase"]},
      {"path":"/dev/zram0","type":"disk","size":8000000000,"mountpoints":["[SWAP]"]},
      {"path":"/dev/sdb","type":"disk","size":61530439680,"model":"Stick","serial":"S2","ro":false,"rm":true,"hotplug":true,
       "pttype":"gpt","mountpoints":[null],"children":[
         {"path":"/dev/sdb1","type":"part","size":4000000000,"start":64,"mountpoints":["/run/initramfs/live"]}]},
      {"path":"/dev/nvme0n1","type":"disk","size":512110190592,"model":"Fast SSD","serial":"S1","ro":false,"rm":false,
       "hotplug":false,"pttype":"gpt","mountpoints":[null],"children":[
         {"path":"/dev/nvme0n1p1","type":"part","size":104857600,"start":2048,"fstype":"vfat","label":"SYSTEM",
          "parttype":"C12A7328-F81F-11D2-BA4B-00A0C93EC93B","mountpoints":[null]},
         {"path":"/dev/nvme0n1p2","type":"part","size":200000000000,"start":206848,"fstype":"ntfs","label":"Win\u202edows",
          "parttype":"ebd0a0a2-b9e5-4433-87c0-68b6b72699c7","mountpoints":[null]}]},
      {"path":"/dev/sdc","type":"disk","size":1000000000,"mountpoints":[null]},
      {"path":"/dev/sdd","type":"disk","size":"500000000000","ro":"0","pttype":"gpt","mountpoints":[null],"children":[
         {"path":"/dev/sdd1","type":"part","size":499000000000,"start":2048,"fstype":"linux_raid_member","mountpoints":[null],
          "children":[{"path":"/dev/md0","type":"raid1","size":499000000000,"mountpoints":[null]}]}]}
    ]}"#;

    #[test]
    fn partitions_without_a_disk() {
        let flat = r#"{"blockdevices":[{"path":"/dev/vda","type":"disk","size":42949672960},
            {"path":"/dev/vda1","type":"part","size":42948624384}]}"#;
        assert!(read(flat).is_err());
    }

    #[test]
    fn what_people_have_opened() {
        let with = |mount: &str| {
            let text = r#"{"blockdevices":[{"path":"/dev/vda","type":"disk","size":42949672960,"children":[
                {"path":"/dev/vda1","type":"part","size":4294967296,"mountpoints":["MOUNT"]}]}]}"#;
            read(&text.replace("MOUNT", mount)).unwrap().remove(0)
        };
        for place in ["/run/media/live/Photos", "/media/Photos"] {
            let disk = with(place);
            assert!(disk.parts[0].is_open && disk.problem().is_none(), "{place}");
        }
        for place in ["/", "/home", "[SWAP]", "/run/initramfs/live", "/iso"] {
            let disk = with(place);
            assert!(
                !disk.parts[0].is_open && disk.problem() == Some("In use"),
                "{place}"
            );
        }
        // Without partitions
        let stick = r#"{"blockdevices":[{"path":"/dev/sdc","type":"disk","size":42949672960,"fstype":"vfat",
            "mountpoints":["/run/media/live/Photos"]}]}"#;
        assert_eq!(read(stick).unwrap()[0].problem(), Some("In use"));
    }

    #[test]
    fn what_there_is() {
        let all = read(LSBLK).unwrap();
        let paths: Vec<&str> = all.iter().map(|d| d.path.as_str()).collect();
        assert_eq!(paths, ["/dev/sdb", "/dev/nvme0n1", "/dev/sdc", "/dev/sdd"]);
        let [stick, ssd, small, raid] = all.as_slice() else {
            panic!("four disks");
        };
        // That of the live system, and what a RAID is made of
        assert_eq!(stick.problem(), Some("In use"));
        assert_eq!(raid.problem(), Some("In use"));
        assert_eq!(small.problem(), Some("Too small"));
        assert_eq!(ssd.problem(), None);
        assert_eq!(ssd.esp().unwrap().path, "/dev/nvme0n1p1");
        assert!(!ssd.parts[1].label.contains('\u{202e}'));
        let gap = ssd.gap().unwrap();
        assert!(gap.start >= ssd.parts[1].start + ssd.parts[1].size);
        assert!(gap.start + gap.size <= ssd.size - MIB);
        assert_eq!((gap.start % MIB, gap.size % MIB), (0, 0));
        assert!(read("{}").is_err());
    }

    #[test]
    fn gaps_are_never_in_a_partition() {
        let part = |start: u64, size: u64| Part {
            start: start * GIB,
            size: size * GIB,
            ..Part::default()
        };
        let mut disk = Disk {
            size: 200 * GIB,
            table: "gpt".into(),
            // Not in the order of their places
            parts: vec![part(150, 10), part(1, 50)],
            ..Disk::default()
        };
        let gap = disk.gap().unwrap();
        assert_eq!(
            gap,
            Gap {
                start: 51 * GIB,
                size: 99 * GIB
            }
        );
        disk.parts.push(part(60, 80));
        // 40 GB are left at the end.
        assert_eq!(disk.gap().unwrap().start, 160 * GIB);
        disk.table = "dos".into();
        assert_eq!(disk.gap(), None);
    }
}
