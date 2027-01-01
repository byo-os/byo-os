//! Disks on Linux: UDisks knows them, and does everything with them. It runs as root, and has polkit ask for a password
//! if that is needed, so nothing here ever sees one.

use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::OwnedFd;
use std::path::Path;
use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::{Duration, Instant};

use byo_kit::component::{Component, list};
use byo_kit::{tr, trn};
use futures_util::StreamExt as _;
use rustix::fs::OFlags;
use tokio::runtime::{Builder, Runtime};
use zbus::message::Type;
use zbus::{Connection, MatchRule, Message, MessageStream, OwnedObjectPath, OwnedVariant, Variant};

use crate::around::{self, Around};
use crate::model::{
    Abilities, Disk, FORMATS, Format, Health, Lock, MIB, Place, Scheme, Taken, Volume,
};
use crate::work::{Secret, Sink, System, Trouble};

pub static COMPONENT: LazyLock<&Component> = LazyLock::new(|| list::component("udisks"));

const NAME: &str = "org.freedesktop.UDisks2";
const ROOT: &str = "/org/freedesktop/UDisks2";
const MANAGER: &str = "/org/freedesktop/UDisks2/Manager";
const PROPS: &str = "org.freedesktop.DBus.Properties";

const BLOCK: &str = "org.freedesktop.UDisks2.Block";
const PARTITION: &str = "org.freedesktop.UDisks2.Partition";
const TABLE: &str = "org.freedesktop.UDisks2.PartitionTable";
const FILES: &str = "org.freedesktop.UDisks2.Filesystem";
const ENCRYPTED: &str = "org.freedesktop.UDisks2.Encrypted";
const SWAP: &str = "org.freedesktop.UDisks2.Swapspace";
const LOOP: &str = "org.freedesktop.UDisks2.Loop";
const DRIVE: &str = "org.freedesktop.UDisks2.Drive";
const ATA: &str = "org.freedesktop.UDisks2.Drive.Ata";
const NVME: &str = "org.freedesktop.UDisks2.NVMe.Controller";

type Map = HashMap<String, OwnedVariant>;
type Objects = BTreeMap<String, HashMap<String, Map>>;
type Options<'a> = HashMap<&'a str, Variant<'a>>;

// -- Reading what it says ------------------------------------------------------

/// The path of an object that isn't there is `/`.
fn text(map: &Map, name: &str) -> String {
    match map.get(name).map(|v| &**v) {
        Some(Variant::Str(text)) => text.as_str().trim().to_owned(),
        Some(Variant::ObjectPath(path)) if path.as_str() != "/" => path.as_str().to_owned(),
        _ => String::new(),
    }
}

fn number(map: &Map, name: &str) -> f64 {
    match map.get(name).map(|v| &**v) {
        Some(Variant::U8(n)) => f64::from(*n),
        Some(Variant::U16(n)) => f64::from(*n),
        Some(Variant::I32(n)) => f64::from(*n),
        Some(Variant::U32(n)) => f64::from(*n),
        Some(Variant::I64(n)) => *n as f64,
        Some(Variant::U64(n)) => *n as f64,
        Some(Variant::F64(n)) => *n,
        _ => 0.0,
    }
}

/// Exact, unlike `number`
fn bytes(map: &Map, name: &str) -> u64 {
    match map.get(name).map(|v| &**v) {
        Some(Variant::U64(n)) => *n,
        _ => 0,
    }
}

fn is(map: &Map, name: &str) -> bool {
    matches!(map.get(name).map(|v| &**v), Some(Variant::Bool(true)))
}

/// Paths of files are bytes with a zero at the end.
fn path_in(value: &Variant) -> String {
    let Variant::Array(all) = value else {
        return String::new();
    };
    let byte = |v: &Variant| match v {
        Variant::U8(byte) if *byte != 0 => Some(*byte),
        _ => None,
    };
    let all: Vec<u8> = all.iter().map_while(byte).collect();
    String::from_utf8_lossy(&all).into_owned()
}

fn path(map: &Map, name: &str) -> String {
    map.get(name).map(|v| path_in(v)).unwrap_or_default()
}

fn list_of(map: &Map, name: &str) -> Vec<String> {
    let Some(Variant::Array(all)) = map.get(name).map(|v| &**v) else {
        return Vec::new();
    };
    let one = |v: &Variant| match v {
        Variant::Str(text) => text.as_str().to_owned(),
        other => path_in(other),
    };
    all.iter().map(one).collect()
}

/// Which programs for a file system are installed
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Tools {
    makes: bool,
    checks: bool,
    repairs: bool,
    shrinks: bool,
    grows: bool,
}

type Support = HashMap<String, Tools>;

/// What it can be asked about besides those that it can make
const OTHERS: [&str; 1] = ["f2fs"];

/// Bits of what `CanResize` says, for something that isn't mounted
const SHRINKS: u64 = 1 << 1;
const GROWS: u64 = 1 << 2;

struct Reader<'a> {
    objects: &'a Objects,
    around: &'a Around,
    support: &'a Support,
}

/// What some kinds of partitions are for, by their number in either kind of table
fn purpose(kind: &str) -> Option<(&'static str, bool)> {
    Some(match &*kind.to_lowercase() {
        "c12a7328-f81f-11d2-ba4b-00a0c93ec93b" | "0xef" => (tr!("EFI System Partition"), true),
        "21686148-6449-6e6f-744e-656564454649" => (tr!("BIOS Boot Partition"), true),
        "e3c9e316-0b5c-4db8-817d-f92df00215ae" => (tr!("Microsoft Reserved Partition"), true),
        "de94bba4-06d1-4d40-a16a-bfd50179d6ac" | "0x27" => {
            (tr!("Windows Recovery Partition"), true)
        }
        "bc13c2ff-59e6-4262-a352-b275fd6f7172" => (tr!("Boot Loader Partition"), true),
        // Translators: Space on a disk that is used when memory is full
        "0657fd6d-a4ab-43c4-84e5-0933c84b4f4f" | "0x82" => (tr!("Swap"), false),
        _ => return None,
    })
}

/// `/dev/sda1` is `sda1` to the kernel.
fn kernel_name(device: &str) -> &str {
    device.strip_prefix("/dev/").unwrap_or(device)
}

impl<'a> Reader<'a> {
    fn get(&self, path: &str, interface: &str) -> Option<&'a Map> {
        self.objects.get(path)?.get(interface)
    }

    fn disks(&self) -> Vec<Disk> {
        let blocks = self.objects.iter();
        let blocks = blocks.filter_map(|(path, all)| Some((path, all, all.get(BLOCK)?)));
        let is_disk = |(_, all, block): &(&String, &HashMap<String, Map>, &Map)| {
            let device = path(block, "Device");
            let is_empty_loop = all.get(LOOP).is_some_and(|l| {
                let file = path(l, "BackingFile");
                // Apps of Snap are images, too, which nobody wants to see.
                file.is_empty() || file.starts_with("/var/lib/snapd/")
            });
            let is_hidden = ["zram", "ram"].iter().any(|n| {
                let rest = kernel_name(&device).strip_prefix(n);
                rest.is_some_and(|r| r.starts_with(|c: char| c.is_ascii_digit()))
            });
            !all.contains_key(PARTITION)
                && text(block, "CryptoBackingDevice").is_empty()
                && !is(block, "HintIgnore")
                && bytes(block, "Size") > 0
                && !is_empty_loop
                && !is_hidden
        };
        let mut disks: Vec<_> = blocks
            .filter(is_disk)
            .map(|(path, all, block)| self.disk(path, all, block))
            .collect();
        self.mark_shared(&mut disks);
        disks.sort_by(|a, b| (a.place, &a.device).cmp(&(b.place, &b.device)));
        disks
    }

    /// Btrfs can be on several disks, of which only one is said to be mounted.
    fn mark_shared(&self, disks: &mut [Disk]) {
        let all = disks.iter().flat_map(|d| &d.volumes);
        let used: Vec<String> = all
            .filter(|v| v.format == "btrfs" && (v.is_system || v.is_mounted()))
            .map(|v| v.content_uuid.clone())
            .filter(|uuid| !uuid.is_empty())
            .collect();
        for disk in disks {
            for volume in &mut disk.volumes {
                if volume.format != "btrfs" || !used.contains(&volume.content_uuid) {
                    continue;
                }
                let count = used.iter().filter(|u| **u == volume.content_uuid).count();
                if !volume.is_system && (count > 1 || !volume.is_mounted()) {
                    volume.taken = Taken::Btrfs;
                }
            }
        }
    }

    fn disk(&self, path: &str, all: &HashMap<String, Map>, block: &Map) -> Disk {
        let device = self::path(block, "Device");
        let preferred = self::path(block, "PreferredDevice");
        let drive_path = text(block, "Drive");
        let none = Map::new();
        let drive = self.get(&drive_path, DRIVE).unwrap_or(&none);
        let image = all.get(LOOP).map(|l| self::path(l, "BackingFile"));
        let image = image.unwrap_or_default();
        let bus = text(drive, "ConnectionBus");
        let is_removable = is(drive, "Removable") || is(drive, "MediaRemovable");
        let place = match (&*image, &*drive_path) {
            ("", "") => Place::Virtual,
            ("", _) if is_removable || matches!(&*bus, "usb" | "sdio" | "ieee1394") => {
                Place::External
            }
            ("", _) => Place::Internal,
            _ => Place::Image,
        };
        let (vendor, model) = (text(drive, "Vendor"), text(drive, "Model"));
        let name = match place {
            Place::Image => image.rsplit('/').next().unwrap_or_default().to_owned(),
            Place::Virtual => {
                let name = preferred.strip_prefix("/dev/mapper/");
                name.unwrap_or(kernel_name(&preferred)).to_owned()
            }
            // Many models begin with who has made them.
            _ if model.starts_with(&vendor) || vendor == "ATA" => model,
            _ if model.is_empty() => vendor,
            _ => format!("{vendor} {model}"),
        };
        let is_system = self.around.system.contains(kernel_name(&device))
            || !self.around.is_known && place != Place::External && place != Place::Image;
        let (health, facts) = self.health(&drive_path);
        let table = all.get(TABLE);
        let can_eject = match place {
            Place::Image => true,
            Place::External => {
                is(drive, "Ejectable") || is(drive, "CanPowerOff") || is(drive, "Optical")
            }
            _ => false,
        };
        let mut disk = Disk {
            id: path.to_owned(),
            device,
            name,
            serial: text(drive, "Serial"),
            size: bytes(block, "Size"),
            bus: match &*bus {
                "usb" => "USB".to_owned(),
                "sdio" => tr!("SD card").to_owned(),
                "ieee1394" => "FireWire".to_owned(),
                _ if drive_path.contains("NVMe") || device_is_nvme(block) => "NVMe".to_owned(),
                "" if all.contains_key(LOOP) => tr!("Disk image").to_owned(),
                "" if self.get(&drive_path, ATA).is_some() => "SATA".to_owned(),
                other => other.to_uppercase(),
            },
            place,
            // Zero means that it doesn't turn, and -1 that it does.
            is_solid: match drive.get("RotationRate").map(|v| &**v) {
                Some(Variant::I32(0)) => Some(true),
                Some(Variant::I32(_)) => Some(false),
                _ => None,
            },
            is_read_only: is(block, "ReadOnly"),
            can_eject,
            scheme: table.and_then(|t| match &*text(t, "Type") {
                "gpt" => Some(Scheme::Gpt),
                "dos" => Some(Scheme::Mbr),
                _ => None,
            }),
            has_extended: false,
            health,
            facts,
            image,
            is_system,
            volumes: Vec::new(),
        };
        self.fill(&mut disk, path, all);
        disk
    }

    fn fill(&self, disk: &mut Disk, path: &str, all: &HashMap<String, Map>) {
        if all.contains_key(TABLE) {
            for (id, part) in self.objects {
                let Some(partition) = part.get(PARTITION) else {
                    continue;
                };
                if text(partition, "Table") != path {
                    continue;
                }
                // The partitions in it are listed, too.
                if is(partition, "IsContainer") {
                    disk.has_extended = true;
                } else {
                    disk.volumes.extend(self.volume(id, Some(partition)));
                }
            }
        } else {
            let whole = self.volume(path, None);
            // Without anything on it, there is no volume.
            let is_used = |v: &Volume| !v.format.is_empty() || v.taken != Taken::No;
            disk.volumes.extend(whole.filter(is_used));
        }
        disk.volumes.sort_by_key(|v| v.offset);
        if disk.is_system {
            for volume in &mut disk.volumes {
                // Nobody knows what for the system needs those that aren't ordinary volumes.
                volume.is_system |= !self.around.is_known
                    || volume.is_minor
                    || !volume.is_partition
                    || !volume.can_mount && volume.lock == Lock::None;
            }
        }
    }

    fn volume(&self, id: &str, partition: Option<&Map>) -> Option<Volume> {
        let outer = self.objects.get(id)?;
        let block = outer.get(BLOCK)?;
        let device = path(block, "Device");
        let encrypted = outer.get(ENCRYPTED);
        let inner_id = encrypted.and_then(|e| {
            let said = Some(text(e, "CleartextDevice")).filter(|c| !c.is_empty());
            // Older versions don't say it there.
            said.or_else(|| {
                let is_it = |all: &HashMap<String, Map>| {
                    let block = all.get(BLOCK);
                    block.is_some_and(|b| text(b, "CryptoBackingDevice") == id)
                };
                let mut all = self.objects.iter();
                all.find(|(_, all)| is_it(all))
                    .map(|(path, _)| path.clone())
            })
        });
        let inner_id = inner_id.filter(|i| self.get(i, BLOCK).is_some());
        let lock = match (encrypted, &inner_id) {
            (None, _) => Lock::None,
            (_, None) => Lock::Locked,
            (_, Some(_)) => Lock::Unlocked,
        };
        let inner_id = inner_id.unwrap_or_else(|| id.to_owned());
        let inner = self.objects.get(&inner_id)?;
        let inside = inner.get(BLOCK)?;
        let format = text(inside, "IdType");
        let tools = self.support.get(&format).copied().unwrap_or_default();
        let files = inner.get(FILES);
        let mounts = files.map_or(Vec::new(), |f| list_of(f, "MountPoints"));
        let names = [device.clone(), path(inside, "Device")];
        let is_any = |set: &std::collections::HashSet<String>| {
            names.iter().any(|n| set.contains(kernel_name(n)))
        };
        // The device itself being held is what unlocking it means.
        let is_held = self.around.held.contains(kernel_name(&names[1]));
        let taken = if inner.get(SWAP).is_some_and(|s| is(s, "Active")) {
            Taken::Swap
        } else {
            match &*format {
                // Pools don't say whether they are used.
                "zfs_member" => Taken::Pool,
                "LVM2_member" if is_held => Taken::Group,
                "linux_raid_member" if is_held => Taken::Raid,
                _ if is_held => Taken::Device,
                _ => Taken::No,
            }
        };
        let type_name = partition.map(|p| text(p, "Type")).unwrap_or_default();
        let purpose = purpose(&type_name).filter(|_| partition.is_some());
        let kind = match (purpose, lock, &*format) {
            (Some((name, _)), ..) => name.to_owned(),
            (_, Lock::Locked, _) => tr!("Encrypted Volume").to_owned(),
            (.., "") => tr!("Unknown").to_owned(),
            (.., "swap") => tr!("Swap").to_owned(),
            (.., "LVM2_member") => tr!("LVM Volume").to_owned(),
            (.., "linux_raid_member") => tr!("RAID Volume").to_owned(),
            _ => String::new(),
        };
        // Whoever has partitioned it may have given it a name.
        let label = Some(text(inside, "IdLabel")).filter(|l| !l.is_empty());
        let name = label.or_else(|| {
            let name = partition.map(|p| text(p, "Name"))?;
            Some(name).filter(|n| !n.is_empty())
        });
        // A file system in an encrypted partition has another size, which would have to change along.
        let is_plain = partition.is_some() && lock == Lock::None;
        Some(Volume {
            id: id.to_owned(),
            offset: partition.map_or(0, |p| bytes(p, "Offset")),
            size: partition.map_or(bytes(block, "Size"), |p| bytes(p, "Size")),
            name: name.unwrap_or_default(),
            format,
            kind,
            uuid: partition.map(|p| text(p, "UUID")).unwrap_or_default(),
            content_uuid: text(block, "IdUUID"),
            used: mounts
                .first()
                .and_then(|m| self.around.used.get(m).copied()),
            lock,
            taken,
            is_system: is_any(&self.around.system),
            is_partition: partition.is_some(),
            is_minor: purpose.is_some_and(|(_, is_minor)| is_minor),
            container: None,
            can_mount: files.is_some(),
            can_check: files.is_some() && tools.checks,
            can_repair: files.is_some() && tools.repairs,
            can_rename: files.is_some() && tools.makes,
            // Before both, it has to be repaired.
            can_shrink: is_plain && files.is_some() && tools.shrinks && tools.repairs,
            can_grow: is_plain && files.is_some() && tools.grows && tools.repairs,
            device,
            mounts,
            inner: inner_id,
        })
    }

    /// What the disk says about itself
    fn health(&self, drive: &str) -> (Health, Vec<(String, String)>) {
        let mut facts = Vec::new();
        let mut add = |name: &str, value: String| facts.push((name.to_owned(), value));
        let mut hours = 0.0;
        let mut kelvin = 0.0;
        let mut health = Health::Unknown;
        if let Some(ata) = self.get(drive, ATA).filter(|a| is(a, "SmartEnabled")) {
            // It wasn't asked yet otherwise.
            if number(ata, "SmartUpdated") > 0.0 {
                health = match is(ata, "SmartFailing") {
                    true => Health::Failing,
                    false => Health::Good,
                };
                let bad = number(ata, "SmartNumBadSectors");
                if bad > 0.0 {
                    add(tr!("Bad sectors"), format!("{bad:.0}"));
                }
                hours = number(ata, "SmartPowerOnSeconds") / 3600.0;
                kelvin = number(ata, "SmartTemperature");
            }
        } else if let Some(nvme) = self.get(drive, NVME)
            && number(nvme, "SmartUpdated") > 0.0
        {
            health = match list_of(nvme, "SmartCriticalWarning").is_empty() {
                true => Health::Good,
                false => Health::Failing,
            };
            hours = number(nvme, "SmartPowerOnHours");
            kelvin = number(nvme, "SmartTemperature");
        }
        if kelvin > 200.0 {
            add(tr!("Temperature"), format!("{:.0} °C", kelvin - 273.15));
        }
        if hours >= 1.0 {
            let time = trn!("{count} hour", "{count} hours", hours.round());
            add(tr!("Power-on time"), time);
        }
        (health, facts)
    }
}

fn device_is_nvme(block: &Map) -> bool {
    path(block, "Device").starts_with("/dev/nvme")
}

// -- Talking to it -------------------------------------------------------------

pub struct Linux {
    runtime: Runtime,
    connection: Mutex<Option<Connection>>,
    /// It is asked for these again after a while, as someone can install more.
    support: Mutex<Option<(Instant, Support)>>,
}

const SUPPORT_LASTS: Duration = Duration::from_secs(60);

fn explain(error: &zbus::Error) -> String {
    let zbus::Error::MethodError(name, text, _) = error else {
        // It is about D-Bus, which means nothing to people. The disks are read every few seconds, so say it once.
        static SAID: Mutex<String> = Mutex::new(String::new());
        let text = error.to_string();
        let mut said = SAID.lock().unwrap_or_else(PoisonError::into_inner);
        if *said != text {
            tracing::warn!("the disk service: {text}");
            *said = text;
        }
        return tr!("The disk service isn’t running.").to_owned();
    };
    let name = name.as_str();
    let end = name.rsplit('.').next().unwrap_or_default();
    match end {
        "NotAuthorizedDismissed" => tr!("The password wasn’t entered.").to_owned(),
        "NotAuthorized" | "NotAuthorizedCanObtain" => {
            tr!("You don’t have permission to do this.").to_owned()
        }
        "DeviceBusy" => {
            tr!("It is in use. Quit apps that have files open on it, then try again.").to_owned()
        }
        "AlreadyMounted" => tr!("It is already mounted.").to_owned(),
        "NotMounted" => tr!("It isn’t mounted.").to_owned(),
        "Timedout" => tr!("The disk isn’t responding.").to_owned(),
        _ => text.as_deref().unwrap_or(name).trim().to_owned(),
    }
}

fn is_missing(error: &zbus::Error) -> bool {
    matches!(error, zbus::Error::FDO(e) if matches!(**e, zbus::fdo::Error::ServiceUnknown(_)))
}

fn none<'a>() -> Options<'a> {
    Options::new()
}

impl Linux {
    pub fn new() -> io::Result<Self> {
        let runtime = Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()?;
        Ok(Self {
            runtime,
            connection: Mutex::new(None),
            support: Mutex::new(None),
        })
    }

    fn connection(&self) -> zbus::Result<Connection> {
        let mut connection = self.connection.lock().expect("nobody panics with it");
        if let Some(connection) = &*connection {
            return Ok(connection.clone());
        }
        let new = self.runtime.block_on(Connection::system())?;
        *connection = Some(new.clone());
        Ok(new)
    }

    /// Call something, and wait for as long as it takes.
    fn try_call<B>(
        &self,
        path: &str,
        interface: &str,
        method: &str,
        body: &B,
    ) -> zbus::Result<Message>
    where
        B: serde::Serialize + zbus::DynamicType,
    {
        let connection = self.connection()?;
        let call = connection.call_method(Some(NAME), path, Some(interface), method, body);
        self.runtime.block_on(call)
    }

    fn call<B>(
        &self,
        path: &str,
        interface: &str,
        method: &str,
        body: &B,
    ) -> Result<Message, String>
    where
        B: serde::Serialize + zbus::DynamicType,
    {
        let result = self.try_call(path, interface, method, body);
        result.map_err(|e| {
            tracing::info!("{method} of {path}: {e}");
            explain(&e)
        })
    }

    fn objects(&self) -> zbus::Result<Objects> {
        type All = HashMap<OwnedObjectPath, HashMap<String, Map>>;
        let manager = "org.freedesktop.DBus.ObjectManager";
        let answer = self.try_call(ROOT, manager, "GetManagedObjects", &())?;
        let all: All = answer.body().deserialize()?;
        let all = all.into_iter();
        Ok(all
            .map(|(path, all)| (path.as_str().to_owned(), all))
            .collect())
    }

    /// Whether the program for something is there. Something that UDisks doesn't know is an error.
    fn can(&self, method: &str, format: &str) -> bool {
        let answer = self.try_call(
            MANAGER,
            "org.freedesktop.UDisks2.Manager",
            method,
            &(format,),
        );
        let read = |m: Message| -> Option<bool> {
            let ((can, _),): ((bool, String),) = m.body().deserialize().ok()?;
            Some(can)
        };
        answer.ok().and_then(read).unwrap_or(false)
    }

    fn tools(&self, format: &str) -> Tools {
        let manager = "org.freedesktop.UDisks2.Manager";
        let sizes = self.try_call(MANAGER, manager, "CanResize", &(format,));
        let read = |m: Message| -> Option<u64> {
            let ((can, flags, _),): ((bool, u64, String),) = m.body().deserialize().ok()?;
            can.then_some(flags)
        };
        let flags = sizes.ok().and_then(read).unwrap_or(0);
        Tools {
            makes: self.can("CanFormat", format),
            checks: self.can("CanCheck", format),
            repairs: self.can("CanRepair", format),
            shrinks: flags & SHRINKS != 0,
            grows: flags & GROWS != 0,
        }
    }

    fn support(&self) -> Support {
        let mut known = self.support.lock().expect("nobody panics with it");
        if let Some((when, support)) = &*known
            && when.elapsed() < SUPPORT_LASTS
        {
            return support.clone();
        }
        let is_ours = |f: &&Format| !matches!(f.name, "apfs" | "hfsplus");
        let names = FORMATS.iter().filter(is_ours).map(|f| f.name);
        let support: Support = names
            .chain(OTHERS)
            .map(|name| (name.to_owned(), self.tools(name)))
            .collect();
        *known = Some((Instant::now(), support.clone()));
        support
    }

    fn format(&self, id: &str, format: &str, options: Options) -> Result<(), String> {
        self.call(id, BLOCK, "Format", &(format, options)).map(drop)
    }

    fn open(&self, id: &str, mode: &str, more: OFlags) -> Result<File, String> {
        // Nobody else may use it in the meantime.
        let flags = (OFlags::EXCL | OFlags::CLOEXEC | more).bits() as i32;
        let options = Options::from([("flags", Variant::from(flags))]);
        let answer = self.call(id, BLOCK, "OpenDevice", &(mode, options))?;
        let fd: zbus::Result<zbus::OwnedFd> = answer.body().deserialize();
        let fd =
            fd.map_err(|e| tr!("The disk service didn’t open the disk: {error}", error = e))?;
        Ok(File::from(OwnedFd::from(fd)))
    }

    fn drive_of(&self, disk: &Disk) -> Result<(String, bool), String> {
        let objects = self.objects().map_err(|e| explain(&e))?;
        let get = |path: &str, interface: &str| objects.get(path)?.get(interface);
        let block = get(&disk.id, BLOCK).ok_or(tr!("The disk was disconnected."))?;
        let path = text(block, "Drive");
        let powers_off = get(&path, DRIVE).is_some_and(|d| is(d, "CanPowerOff"));
        Ok((path, powers_off))
    }
}

/// How a new file system is made
fn making<'a>(format: &Format, name: &'a str) -> Options<'a> {
    let mut options = none();
    // Whoever makes it can write to it.
    if matches!(format.name, "ext4" | "btrfs" | "xfs") {
        options.insert("take-ownership", Variant::from(true));
    }
    if !name.is_empty() {
        options.insert("label", Variant::from(name));
    }
    options
}

/// What a partition with this is called in the table
fn type_for(format: &Format, scheme: Scheme) -> &'static str {
    let is_ours = matches!(format.name, "ext4" | "btrfs" | "xfs");
    match (scheme, is_ours, format.name) {
        (Scheme::Gpt, true, _) => "0fc63daf-8483-4772-8e79-3d69d8477de4",
        (Scheme::Gpt, false, _) => "ebd0a0a2-b9e5-4433-87c0-68b6b72699c7",
        (Scheme::Mbr, true, _) => "0x83",
        (Scheme::Mbr, _, "vfat") => "0x0c",
        (Scheme::Mbr, ..) => "0x07",
    }
}

struct Device(File);

impl Write for Device {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.0.write(data)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

impl Sink for Device {
    fn finish(self: Box<Self>) -> Result<(), String> {
        let end = self.0.sync_all();
        end.map_err(|e| tr!("Writing failed: {error}", error = e))
    }
}

impl System for Linux {
    fn list(&self) -> Result<(Vec<Disk>, Abilities), Trouble> {
        let objects = self.objects().map_err(|e| match is_missing(&e) {
            true => Trouble::Missing,
            false => Trouble::Failed(explain(&e)),
        })?;
        let support = self.support();
        let files = objects.values().filter_map(|all| all.get(FILES));
        let around = around::now(files.flat_map(|f| list_of(f, "MountPoints")));
        let reader = Reader {
            objects: &objects,
            around: &around,
            support: &support,
        };
        let makes = |f: &&Format| support.get(f.name).is_some_and(|t| t.makes);
        let can = Abilities {
            formats: FORMATS.iter().filter(makes).collect(),
            is_live: false,
        };
        Ok((reader.disks(), can))
    }

    fn watch(&self, tell: Box<dyn Fn() + Send>) -> bool {
        let Ok(connection) = self.connection() else {
            return false;
        };
        let rule = MatchRule::builder()
            .msg_type(Type::Signal)
            .sender(NAME)
            .path_namespace(ROOT)
            .build();
        let Ok(rule) = rule else {
            return false;
        };
        self.runtime.spawn(async move {
            let mut signals = match MessageStream::for_match_rule(rule, &connection, None).await {
                Ok(signals) => signals,
                Err(e) => return tracing::warn!("can't hear about disks: {e}"),
            };
            while signals.next().await.is_some() {
                tell();
            }
        });
        true
    }

    fn mount(&self, volume: &Volume) -> Result<(), String> {
        self.call(&volume.inner, FILES, "Mount", &(none(),))
            .map(drop)
    }

    fn unmount(&self, volume: &Volume) -> Result<(), String> {
        // It can be mounted in several places.
        for _ in &volume.mounts {
            self.call(&volume.inner, FILES, "Unmount", &(none(),))?;
        }
        Ok(())
    }

    fn unlock(&self, volume: &Volume, password: &Secret) -> Result<(), String> {
        let body = (&*password.0, none());
        let result = self.try_call(&volume.id, ENCRYPTED, "Unlock", &body);
        let wrong = |e: zbus::Error| match &e {
            // It doesn't say why, only that activating it failed.
            zbus::Error::MethodError(name, ..) if name.as_str().ends_with(".Failed") => {
                tr!("The password may be incorrect.").to_owned()
            }
            _ => explain(&e),
        };
        result.map(drop).map_err(wrong)
    }

    fn lock(&self, volume: &Volume) -> Result<(), String> {
        self.call(&volume.id, ENCRYPTED, "Lock", &(none(),))
            .map(drop)
    }

    fn eject(&self, disk: &Disk) -> Result<(), String> {
        if !disk.image.is_empty() {
            return self.call(&disk.id, LOOP, "Delete", &(none(),)).map(drop);
        }
        let (drive, powers_off) = self.drive_of(disk)?;
        // Without power, it is safe to pull it out.
        let method = if powers_off { "PowerOff" } else { "Eject" };
        self.call(&drive, DRIVE, method, &(none(),)).map(drop)
    }

    fn check(&self, volume: &Volume) -> Result<bool, String> {
        let answer = self.call(&volume.inner, FILES, "Check", &(none(),))?;
        answer.body().deserialize().map_err(|e| explain(&e))
    }

    fn repair(&self, volume: &Volume) -> Result<bool, String> {
        let answer = self.call(&volume.inner, FILES, "Repair", &(none(),))?;
        answer.body().deserialize().map_err(|e| explain(&e))
    }

    fn rename(&self, volume: &Volume, name: &str) -> Result<(), String> {
        self.call(&volume.inner, FILES, "SetLabel", &(name, none()))
            .map(drop)
    }

    fn erase_disk(
        &self,
        disk: &Disk,
        scheme: Scheme,
        format: &Format,
        name: &str,
    ) -> Result<(), String> {
        let table = match scheme {
            Scheme::Gpt => "gpt",
            Scheme::Mbr => "dos",
        };
        self.format(&disk.id, table, none())?;
        // All that there is
        self.add_with(&disk.id, scheme, MIB, 0, format, name)
    }

    fn erase_volume(
        &self,
        _: &Disk,
        volume: &Volume,
        format: &Format,
        name: &str,
    ) -> Result<(), String> {
        let mut options = making(format, name);
        if volume.is_partition {
            options.insert("update-partition-type", Variant::from(true));
        }
        self.format(&volume.id, format.name, options)
    }

    fn delete(&self, _: &Disk, volume: &Volume) -> Result<(), String> {
        self.call(&volume.id, PARTITION, "Delete", &(none(),))
            .map(drop)
    }

    fn add(
        &self,
        disk: &Disk,
        offset: u64,
        size: u64,
        format: &Format,
        name: &str,
    ) -> Result<(), String> {
        let scheme = disk.scheme.ok_or(tr!("This disk has no partition map."))?;
        self.add_with(&disk.id, scheme, offset, size, format, name)
    }

    fn resize(&self, _: &Disk, volume: &Volume, size: u64) -> Result<(), String> {
        let resize = |interface: &str, size: u64| {
            self.call(&volume.id, interface, "Resize", &(size, none()))
                .map(drop)
        };
        if !self.repair(volume)? {
            return Err(tr!(
                "The file system has errors that couldn’t be repaired. Nothing was resized."
            )
            .into());
        }
        if size >= volume.size {
            resize(PARTITION, size)?;
            return resize(FILES, 0);
        }
        // The file system gets a bit smaller than the partition first, so that nothing of it can be cut off, however
        // the end of that is aligned. Then it takes all of it.
        resize(FILES, size.saturating_sub(4 * MIB))?;
        let result = resize(PARTITION, size);
        let filled = resize(FILES, 0);
        result.and(filled)
    }

    fn read(&self, disk: &Disk, volume: Option<&Volume>) -> Result<Box<dyn Read + Send>, String> {
        let id = volume.map_or(&disk.id, |v| &v.id);
        Ok(Box::new(self.open(id, "r", OFlags::empty())?))
    }

    fn write(&self, disk: &Disk, volume: Option<&Volume>) -> Result<Box<dyn Sink>, String> {
        let id = volume.map_or(&disk.id, |v| &v.id);
        // What is written is really there then, and not only in memory. Otherwise it would seem to be much faster than it is.
        Ok(Box::new(Device(self.open(id, "w", OFlags::SYNC)?)))
    }

    fn attach(&self, path: &Path) -> Result<String, String> {
        let file =
            File::open(path).map_err(|e| tr!("The file couldn’t be read: {error}", error = e))?;
        let options = Options::from([("read-only", Variant::from(true))]);
        let body = (zbus::Fd::from(&file), options);
        let manager = "org.freedesktop.UDisks2.Manager";
        let answer = self.call(MANAGER, manager, "LoopSetup", &body)?;
        let id: OwnedObjectPath = answer.body().deserialize().map_err(|e| explain(&e))?;
        let answer = self.call(id.as_str(), PROPS, "Get", &(BLOCK, "Device"))?;
        let device: OwnedVariant = answer.body().deserialize().map_err(|e| explain(&e))?;
        Ok(path_in(&device))
    }
}

impl Linux {
    fn add_with(
        &self,
        disk: &str,
        scheme: Scheme,
        offset: u64,
        size: u64,
        format: &Format,
        name: &str,
    ) -> Result<(), String> {
        // Only one of the tables has names.
        let of_partition = match scheme {
            Scheme::Gpt => name,
            Scheme::Mbr => "",
        };
        let kind = type_for(format, scheme);
        let options = making(format, name);
        let body = (
            offset,
            size,
            kind,
            of_partition,
            none(),
            format.name,
            options,
        );
        self.call(disk, TABLE, "CreatePartitionAndFormat", &body)
            .map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::GIB;

    fn own<'a>(value: impl Into<Variant<'a>>) -> OwnedVariant {
        let value: Variant<'a> = value.into();
        OwnedVariant::try_from(value).unwrap()
    }

    /// As paths of files are sent
    fn file(path: &str) -> Vec<u8> {
        path.bytes().chain([0]).collect()
    }

    fn map(all: Vec<(&str, OwnedVariant)>) -> Map {
        all.into_iter().map(|(n, v)| (n.to_owned(), v)).collect()
    }

    fn id(name: &str) -> String {
        format!("{ROOT}/block_devices/{name}")
    }

    fn object(name: &str) -> Variant<'static> {
        Variant::from(zbus::ObjectPath::try_from(name.to_owned()).unwrap())
    }

    fn block(name: &str, drive: &str, size: u64, format: &str) -> Map {
        map(vec![
            ("Device", own(file(&format!("/dev/{name}")))),
            ("PreferredDevice", own(file(&format!("/dev/{name}")))),
            ("Size", own(size)),
            ("Drive", own(object(drive))),
            ("CryptoBackingDevice", own(object("/"))),
            ("IdType", own(format)),
            ("IdLabel", own(format!("label {name}"))),
            ("IdUUID", own(format!("uuid {name}"))),
        ])
    }

    fn partition(disk: &str, offset: u64, size: u64, kind: &str) -> Map {
        map(vec![
            ("Table", own(object(&id(disk)))),
            ("Offset", own(offset * GIB)),
            ("Size", own(size * GIB)),
            ("Type", own(kind)),
            ("UUID", own("p")),
        ])
    }

    fn mounts(at: &[&str]) -> Map {
        let all: Vec<Vec<u8>> = at.iter().map(|m| file(m)).collect();
        map(vec![("MountPoints", own(all))])
    }

    const LINUX: &str = "0fc63daf-8483-4772-8e79-3d69d8477de4";
    const EFI: &str = "c12a7328-f81f-11d2-ba4b-00a0c93ec93b";

    /// A computer with the system on `sda`, and an encrypted stick
    fn objects() -> Objects {
        let (inside, stick) = ("/drives/inside", "/drives/stick");
        let interfaces = |all: Vec<(&str, Map)>| {
            all.into_iter()
                .map(|(name, map)| (name.to_owned(), map))
                .collect::<HashMap<_, _>>()
        };
        let gpt = || map(vec![("Type", own("gpt"))]);
        let mut cleartext = block("dm-0", "/", 7 * GIB, "ext4");
        cleartext.insert("CryptoBackingDevice".into(), own(object(&id("sdb1"))));
        let all = vec![
            (
                inside.to_owned(),
                interfaces(vec![
                    (
                        DRIVE,
                        map(vec![
                            ("Vendor", own("ATA")),
                            ("Model", own("Example SSD 860")),
                            ("Serial", own("S1")),
                            ("RotationRate", own(0_i32)),
                        ]),
                    ),
                    (
                        ATA,
                        map(vec![
                            ("SmartEnabled", own(true)),
                            ("SmartUpdated", own(5_u64)),
                            ("SmartFailing", own(true)),
                            ("SmartTemperature", own(308.15)),
                        ]),
                    ),
                ]),
            ),
            (
                stick.to_owned(),
                interfaces(vec![(
                    DRIVE,
                    map(vec![
                        ("Vendor", own("Example")),
                        ("Model", own("Stick")),
                        ("ConnectionBus", own("usb")),
                        ("Removable", own(true)),
                        ("CanPowerOff", own(true)),
                    ]),
                )]),
            ),
            (
                id("sda"),
                interfaces(vec![
                    (BLOCK, block("sda", inside, 100 * GIB, "")),
                    (TABLE, gpt()),
                ]),
            ),
            (
                id("sda1"),
                interfaces(vec![
                    (BLOCK, block("sda1", inside, GIB, "vfat")),
                    (PARTITION, partition("sda", 1, 1, EFI)),
                    (FILES, mounts(&[])),
                ]),
            ),
            (
                id("sda2"),
                interfaces(vec![
                    (BLOCK, block("sda2", inside, 50 * GIB, "ext4")),
                    (PARTITION, partition("sda", 2, 50, LINUX)),
                    (FILES, mounts(&["/"])),
                ]),
            ),
            (
                id("sda3"),
                interfaces(vec![
                    (BLOCK, block("sda3", inside, 20 * GIB, "ext4")),
                    (PARTITION, partition("sda", 60, 20, LINUX)),
                    (FILES, mounts(&["/data", "/data2"])),
                ]),
            ),
            (
                id("sdb"),
                interfaces(vec![
                    (BLOCK, block("sdb", stick, 8 * GIB, "")),
                    (TABLE, gpt()),
                ]),
            ),
            (
                id("sdb1"),
                interfaces(vec![
                    (BLOCK, block("sdb1", stick, 7 * GIB, "crypto_LUKS")),
                    (PARTITION, partition("sdb", 1, 7, LINUX)),
                    (ENCRYPTED, map(vec![("CleartextDevice", own(object("/")))])),
                ]),
            ),
            (
                id("dm_2d0"),
                interfaces(vec![(BLOCK, cleartext), (FILES, mounts(&["/media/x"]))]),
            ),
            (
                id("loop0"),
                interfaces(vec![(BLOCK, block("loop0", "/", 0, ""))]),
            ),
            (
                id("zram0"),
                interfaces(vec![(BLOCK, block("zram0", "/", GIB, "swap"))]),
            ),
        ];
        all.into_iter().collect()
    }

    fn read(objects: &Objects, around: &Around) -> Vec<Disk> {
        let all = Tools {
            makes: true,
            checks: true,
            repairs: true,
            shrinks: true,
            grows: true,
        };
        let support = Support::from([("ext4".to_owned(), all)]);
        let reader = Reader {
            objects,
            around,
            support: &support,
        };
        reader.disks()
    }

    fn around() -> Around {
        Around {
            system: ["sda2".into(), "sda".into()].into(),
            is_known: true,
            held: ["sdb1".into()].into(),
            used: [("/data".to_owned(), 5 * GIB)].into(),
        }
    }

    #[test]
    fn a_computer() {
        let disks = read(&objects(), &around());
        let names: Vec<_> = disks.iter().map(|d| &*d.name).collect();
        assert_eq!(names, ["Example SSD 860", "Example Stick"]);
        let [inside, stick] = &disks[..] else {
            panic!("{disks:?}");
        };
        assert_eq!(
            (inside.place, stick.place),
            (Place::Internal, Place::External)
        );
        assert!(inside.is_system && !stick.is_system);
        assert_eq!(inside.health, Health::Failing);
        assert_eq!(inside.is_solid, Some(true));
        let warm = ("Temperature".to_owned(), "35 °C".to_owned());
        assert_eq!(inside.facts, vec![warm]);
        assert_eq!((&*inside.bus, &*stick.bus), ("SATA", "USB"));
        // The EFI partition is needed although nobody has mounted it.
        let system: Vec<_> = inside.volumes.iter().map(|v| v.is_system).collect();
        assert_eq!(system, [true, true, false]);
        let data = &inside.volumes[2];
        assert_eq!(data.mounts, ["/data", "/data2"]);
        assert_eq!((data.used, data.can_shrink), (Some(5 * GIB), true));
        assert_eq!(data.title(), "label sda3");
        // What is in it is that of the unlocked device.
        let secret = &stick.volumes[0];
        assert_eq!(secret.lock, Lock::Unlocked);
        assert_eq!((&*secret.inner, &*secret.format), (&*id("dm_2d0"), "ext4"));
        assert_eq!(secret.content_uuid, "uuid sdb1");
        assert_eq!((secret.taken, secret.can_shrink), (Taken::No, false));
    }

    #[test]
    fn locked() {
        let mut objects = objects();
        objects.remove(&id("dm_2d0"));
        let disks = read(&objects, &around());
        let secret = &disks[1].volumes[0];
        assert_eq!((secret.lock, secret.can_mount), (Lock::Locked, false));
        assert_eq!(secret.format, "crypto_LUKS");
    }

    #[test]
    fn nobody_knows_where_the_system_is() {
        let disks = read(&objects(), &Around::default());
        assert!(disks[0].is_system && disks[0].volumes.iter().all(|v| v.is_system));
        assert!(!disks[1].is_system);
    }

    #[test]
    fn one_file_system_on_two_disks() {
        let mut objects = objects();
        for (name, mounts_at) in [("sda2", vec!["/"]), ("sdb1", vec![])] {
            let object = objects.get_mut(&id(name)).unwrap();
            object.remove(ENCRYPTED);
            object.insert(FILES.into(), mounts(&mounts_at));
            let block = object.get_mut(BLOCK).unwrap();
            block.insert("IdType".into(), own("btrfs"));
            block.insert("IdUUID".into(), own("same"));
        }
        objects.remove(&id("dm_2d0"));
        let mut around = around();
        around.held.clear();
        let disks = read(&objects, &around);
        assert_eq!(disks[1].volumes[0].taken, Taken::Btrfs);
        assert!(disks[0].volumes[1].is_system);
    }

    #[test]
    fn kinds_of_partitions() {
        let of = |name, scheme| type_for(crate::model::format_of(name).unwrap(), scheme);
        assert_eq!(of("ext4", Scheme::Gpt), LINUX);
        assert_eq!(of("vfat", Scheme::Mbr), "0x0c");
        assert_eq!(of("ntfs", Scheme::Mbr), "0x07");
        assert_eq!(purpose("0xef"), Some(("EFI System Partition", true)));
    }
}
