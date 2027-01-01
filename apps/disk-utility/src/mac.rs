//! Disks on macOS, with `diskutil` and `hdiutil`. They ask for a password by themselves where that is needed.
//!
//! Which disks there are can be tried out anywhere, as only the answers matter.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::fs::{File, OpenOptions};
use std::io::{self, BufRead as _, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::Mutex;

use crate::model::{
    Abilities, Disk, Format, Health, Lock, Place, Scheme, Taken, Volume, format_of,
};
use crate::plist::Plist;
use crate::work::{Secret, Sink, System, Trouble};
use byo_kit::{tr, trc};

const DISKUTIL: &str = "/usr/sbin/diskutil";
const HDIUTIL: &str = "/usr/bin/hdiutil";
/// Opens a device after macOS has asked whether it may
const AUTHOPEN: &str = "/usr/libexec/authopen";

// -- Reading what they say -----------------------------------------------------

/// What there is, each with its own answer
#[derive(Default)]
struct Answers {
    /// `diskutil list -plist`
    list: Option<Plist>,
    /// `diskutil info -plist`, by what it is about
    infos: HashMap<String, Plist>,
    /// `diskutil apfs list -plist`
    apfs: Option<Plist>,
    /// `hdiutil info -plist`
    images: Option<Plist>,
}

/// Our name of a file system, for what `diskutil` calls it
fn format_named(info: &Plist) -> String {
    match &*info.text("FilesystemType") {
        "msdos" => "vfat".to_owned(),
        "hfs" => "hfsplus".to_owned(),
        "cd9660" => "iso9660".to_owned(),
        other => other.to_owned(),
    }
}

/// What some kinds of partitions are for, and whether nobody chooses them
fn purpose(content: &str) -> Option<(&'static str, bool)> {
    Some(match content {
        "EFI" | "C12A7328-F81F-11D2-BA4B-00A0C93EC93B" => (tr!("EFI System Partition"), true),
        "Apple_APFS" => (tr!("APFS Container"), false),
        "Apple_APFS_ISC" => (tr!("iBoot System Container"), true),
        "Apple_APFS_Recovery" => (tr!("Recovery Container"), true),
        "Apple_Boot" | "Apple_KFS" => (tr!("Boot Partition"), true),
        "Apple_partition_map" => (tr!("Partition Map"), true),
        "Microsoft Reserved" => (tr!("Microsoft Reserved Partition"), true),
        "Linux Swap" => (tr!("Swap"), false),
        _ => return None,
    })
}

/// Where the parts of macOS are mounted
fn is_system_mount(point: &str, home: &str) -> bool {
    let is_home = |rest: &str| rest.starts_with('/') || rest.is_empty();
    point == "/"
        || point.starts_with("/System/Volumes/")
        || !point.is_empty() && home.strip_prefix(point).is_some_and(is_home)
}

fn list_in<'a>(answer: Option<&'a Plist>, name: &str) -> &'a [Plist] {
    answer.map_or(&[], |a| a.list(name))
}

impl Answers {
    fn info(&self, id: &str) -> Option<&Plist> {
        self.infos.get(id)
    }

    fn all_disks(&self) -> &[Plist] {
        list_in(self.list.as_ref(), "AllDisksAndPartitions")
    }

    /// The disks that containers have for their volumes, by the partitions that they are in
    fn containers(&self) -> HashMap<String, &Plist> {
        let mut all = HashMap::new();
        for disk in self.all_disks() {
            // One can be on two disks. Its volumes are only shown once.
            if let Some(store) = disk.list("APFSPhysicalStores").first() {
                all.insert(store.text("DeviceIdentifier"), disk);
            }
        }
        all
    }

    fn is_locked(&self, id: &str) -> bool {
        let containers = list_in(self.apfs.as_ref(), "Containers");
        let mut volumes = containers.iter().flat_map(|c| c.list("Volumes"));
        volumes.any(|v| v.text("DeviceIdentifier") == id && v.is("Locked"))
    }

    /// The file that a disk is, if it is an image
    fn image_of(&self, device: &str) -> String {
        let all = list_in(self.images.as_ref(), "images");
        let is_it = |i: &&Plist| {
            let mut entities = i.list("system-entities").iter();
            entities.any(|e| e.text("dev-entry") == device)
        };
        all.iter()
            .find(is_it)
            .map(|i| i.text("image-path"))
            .unwrap_or_default()
    }

    fn disks(&self, home: &str) -> Vec<Disk> {
        let containers = self.containers();
        let all = self.all_disks().iter();
        let all = all.filter(|d| d.list("APFSPhysicalStores").is_empty() && !d.is("OSInternal"));
        let mut disks: Vec<_> = all
            .filter_map(|d| self.disk(d, &containers, home))
            .collect();
        // If nobody can say which it is, it could be any of those that are built in.
        let is_known = disks.iter().any(|d| d.is_system);
        for disk in &mut disks {
            disk.is_system |= !is_known && disk.place == Place::Internal;
            for volume in &mut disk.volumes {
                volume.is_system |= disk.is_system;
            }
        }
        disks.sort_by(|a, b| (a.place, &a.device).cmp(&(b.place, &b.device)));
        disks
    }

    fn disk(
        &self,
        entry: &Plist,
        containers: &HashMap<String, &Plist>,
        home: &str,
    ) -> Option<Disk> {
        let id = entry.text("DeviceIdentifier");
        let info = self.info(&id)?;
        let device = format!("/dev/{id}");
        let bus = info.text("BusProtocol");
        let image = self.image_of(&device);
        let place = match (&*bus, info.is("Internal")) {
            ("Disk Image", _) => Place::Image,
            _ if info.text("VirtualOrPhysical") == "Virtual" => Place::Virtual,
            (_, true) => Place::Internal,
            _ => Place::External,
        };
        let mut volumes = Vec::new();
        for part in entry.list("Partitions") {
            let part_id = part.text("DeviceIdentifier");
            volumes.extend(self.volume(&part_id, part, true));
            if let Some(container) = containers.get(&part_id) {
                self.fill(container, &part_id, &mut volumes);
            }
        }
        // A file system, or a container, on all of it
        if entry.list("Partitions").is_empty() {
            let whole = self.volume(&id, entry, false);
            let is_used = |v: &Volume| !v.format.is_empty() || containers.contains_key(&id);
            volumes.extend(whole.filter(is_used));
            if let Some(container) = containers.get(&id) {
                self.fill(container, &id, &mut volumes);
            }
        }
        let is_system = volumes
            .iter()
            .any(|v| v.mounts.iter().any(|m| is_system_mount(m, home)));
        let name = match place {
            Place::Image if !image.is_empty() => {
                image.rsplit('/').next().unwrap_or_default().to_owned()
            }
            _ => Some(info.text("MediaName"))
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| info.text("IORegistryEntryName")),
        };
        Some(Disk {
            device,
            name,
            // There is no serial number, but this is another one for each disk.
            serial: info.text("DiskUUID"),
            size: info
                .bytes("TotalSize")
                .or(info.bytes("Size"))
                .or(entry.bytes("Size"))?,
            bus,
            place,
            is_solid: info.get("SolidState").map(|_| info.is("SolidState")),
            is_read_only: !(info.is("WritableMedia") || info.is("Writable")),
            can_eject: place != Place::Internal && place != Place::Virtual,
            scheme: match &*entry.text("Content") {
                "GUID_partition_scheme" => Some(Scheme::Gpt),
                "FDisk_partition_scheme" => Some(Scheme::Mbr),
                _ => None,
            },
            has_extended: false,
            health: match &*info.text("SMARTStatus") {
                "Verified" => Health::Good,
                "Failing" => Health::Failing,
                _ => Health::Unknown,
            },
            facts: Vec::new(),
            image,
            is_system,
            volumes,
            id,
        })
    }

    /// The volumes in a container, after the partition that it is in
    fn fill(&self, container: &Plist, partition: &str, volumes: &mut Vec<Volume>) {
        let id = container.text("DeviceIdentifier");
        let info = self.info(&id);
        let size = info.and_then(|i| i.bytes("APFSContainerSize").or(i.bytes("Size")));
        let free = info.and_then(|i| i.bytes("APFSContainerFree"));
        let used = size
            .zip(free)
            .and_then(|(size, free)| size.checked_sub(free));
        if let Some(store) = volumes.iter_mut().find(|v| v.id == partition) {
            store.used = used;
            store.name.clear();
            "apfs".clone_into(&mut store.format);
            tr!("APFS Container").clone_into(&mut store.kind);
            store.can_mount = false;
            store.can_rename = false;
            (store.can_shrink, store.can_grow) = (true, true);
        }
        for entry in container.list("APFSVolumes") {
            let id = entry.text("DeviceIdentifier");
            let Some(mut volume) = self.volume(&id, entry, false) else {
                continue;
            };
            volume.container = Some(partition.to_owned());
            "apfs".clone_into(&mut volume.format);
            volume.used = entry.bytes("CapacityInUse").or(volume.used);
            // The parts of macOS that nobody sees elsewhere, either
            volume.is_minor = entry.is("OSInternal")
                || matches!(&*volume.name, "Preboot" | "Recovery" | "VM" | "Update")
                    && volume.mounts.iter().all(|m| m.starts_with("/System/"));
            if self.is_locked(&id) {
                volume.lock = Lock::Locked;
            }
            volumes.push(volume);
        }
    }

    fn volume(&self, id: &str, entry: &Plist, is_partition: bool) -> Option<Volume> {
        let info = self.info(id)?;
        let format = format_named(info);
        let content = entry.text("Content");
        let purpose = purpose(&content);
        let mut mounts = vec![info.text("MountPoint")];
        // The system itself is a snapshot of a volume.
        let snapshots = entry.list("MountedSnapshots").iter();
        mounts.extend(snapshots.map(|s| s.text("SnapshotMountPoint")));
        mounts.retain(|m| !m.is_empty());
        let size = info
            .bytes("TotalSize")
            .or(info.bytes("Size"))
            .or(entry.bytes("Size"))?;
        let free = info.bytes("FreeSpace").filter(|_| !mounts.is_empty());
        let has_files = !format.is_empty();
        let is_hfs = format == "hfsplus";
        let name = Some(info.text("VolumeName")).filter(|n| !n.is_empty());
        Some(Volume {
            id: id.to_owned(),
            inner: id.to_owned(),
            device: format!("/dev/{id}"),
            offset: info.bytes("PartitionMapPartitionOffset").unwrap_or(0),
            size,
            name: name.unwrap_or_else(|| entry.text("VolumeName")),
            kind: match purpose {
                Some((name, _)) => name.to_owned(),
                None if has_files => String::new(),
                None => tr!("Unknown").to_owned(),
            },
            uuid: info.text("DiskUUID"),
            content_uuid: info.text("VolumeUUID"),
            used: free.and_then(|free| size.checked_sub(free)),
            lock: Lock::None,
            taken: Taken::No,
            is_system: false,
            is_partition,
            is_minor: purpose.is_some_and(|(_, is_minor)| is_minor),
            container: None,
            can_mount: has_files,
            can_check: has_files,
            can_repair: has_files,
            can_rename: has_files,
            can_shrink: is_partition && is_hfs,
            can_grow: is_partition && is_hfs,
            mounts,
            format,
        })
    }
}

// -- Talking to them -----------------------------------------------------------

/// The last thing that a program says is what went wrong.
fn last_line(output: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(output);
    let line = text.lines().rev().map(str::trim).find(|l| !l.is_empty());
    line.map(str::to_owned)
}

/// What it wrote, and whether it was successful
struct Ran {
    out: Vec<u8>,
    error: Option<String>,
}

fn run<S: AsRef<OsStr>>(
    program: &str,
    arguments: &[S],
    input: Option<&str>,
) -> Result<Ran, String> {
    let name = program.rsplit('/').next().unwrap_or(program);
    let cant = |e: io::Error| tr!("“{name}” couldn’t be started: {error}", name, error = e);
    let mut child = Command::new(program)
        .args(arguments)
        // Messages are recognized by their words.
        .env("LC_ALL", "C")
        .stdin(match input {
            Some(_) => Stdio::piped(),
            None => Stdio::null(),
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(cant)?;
    if let (Some(text), Some(mut stdin)) = (input, child.stdin.take()) {
        // If it doesn't read it, it says why.
        let _ = stdin.write_all(text.as_bytes());
    }
    let output = child.wait_with_output().map_err(cant)?;
    let error = (!output.status.success()).then(|| {
        last_line(&output.stderr)
            .or_else(|| last_line(&output.stdout))
            .unwrap_or_else(|| tr!("“{name}” quit unexpectedly.", name))
    });
    Ok(Ran {
        out: output.stdout,
        error,
    })
}

fn diskutil(arguments: &[&str]) -> Result<Vec<u8>, String> {
    let ran = run(DISKUTIL, arguments, None)?;
    match ran.error {
        None => Ok(ran.out),
        Some(error) => {
            tracing::info!("diskutil {}: {error}", arguments[0]);
            Err(error)
        }
    }
}

fn plist(program: &str, arguments: &[&str]) -> Result<Plist, String> {
    let ran = run(program, arguments, None)?;
    let list = Plist::parse(&ran.out);
    let name = program.rsplit('/').next().unwrap_or(program);
    list.ok_or_else(|| {
        let why = ran.error;
        why.unwrap_or_else(|| tr!("The answer of “{name}” couldn’t be read.", name))
    })
}

fn format_name(format: &Format) -> &'static str {
    match format.name {
        "apfs" => "APFS",
        "hfsplus" => "JHFS+",
        "exfat" => "ExFAT",
        _ => "FAT32",
    }
}

/// All need a name here.
fn volume_name(name: &str, format: &Format) -> String {
    match (name, format.name) {
        ("", "vfat") => "UNTITLED".to_owned(),
        // Translators: The name of a volume without one
        ("", _) => trc!("disk", "Untitled").to_owned(),
        (name, _) => name.to_owned(),
    }
}

/// What checking or repairing has found, from how the program has ended and what it says
fn verdict(ran: Ran) -> Result<bool, String> {
    let Some(error) = ran.error else {
        return Ok(true);
    };
    let text = String::from_utf8_lossy(&ran.out).to_lowercase() + &error.to_lowercase();
    let signs = [
        "found corrupt",
        "needs to be repaired",
        "could not be verified completely",
        "could not be repaired",
        "file system check exit code is 8",
    ];
    match signs.iter().any(|s| text.contains(s)) {
        true => Ok(false),
        false => Err(error),
    }
}

#[derive(Default)]
pub struct Mac {
    /// It says when something changes.
    activity: Mutex<Option<Child>>,
}

impl System for Mac {
    fn list(&self) -> Result<(Vec<Disk>, Abilities), Trouble> {
        let list = plist(DISKUTIL, &["list", "-plist"]).map_err(Trouble::Failed)?;
        let mut answers = Answers {
            apfs: plist(DISKUTIL, &["apfs", "list", "-plist"]).ok(),
            images: plist(HDIUTIL, &["info", "-plist"]).ok(),
            ..Answers::default()
        };
        for id in list.list("AllDisks") {
            // Something can be gone in the meantime.
            if let Plist::Text(id) = id
                && let Ok(info) = plist(DISKUTIL, &["info", "-plist", id])
            {
                answers.infos.insert(id.clone(), info);
            }
        }
        answers.list = Some(list);
        let home = byo_kit::folders::home();
        let formats = ["apfs", "hfsplus", "exfat", "vfat"];
        let can = Abilities {
            formats: formats.into_iter().filter_map(format_of).collect(),
            is_live: true,
        };
        Ok((answers.disks(&home.to_string_lossy()), can))
    }

    fn watch(&self, tell: Box<dyn Fn() + Send>) -> bool {
        let child = Command::new(DISKUTIL)
            .arg("activity")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn();
        let Ok(mut child) = child else {
            return false;
        };
        let Some(out) = child.stdout.take() else {
            return false;
        };
        *self.activity.lock().expect("nobody panics with it") = Some(child);
        std::thread::spawn(move || {
            for line in BufReader::new(out).split(b'\n') {
                match line {
                    // It says this again and again when nothing goes on.
                    Ok(line) if line.starts_with(b"***DAIdle") => {}
                    Ok(_) => tell(),
                    Err(_) => break,
                }
            }
        });
        true
    }

    fn end(&self) {
        let child = self.activity.lock().expect("nobody panics with it").take();
        if let Some(mut child) = child {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    fn mount(&self, volume: &Volume) -> Result<(), String> {
        diskutil(&["mount", &volume.id]).map(drop)
    }

    fn unmount(&self, volume: &Volume) -> Result<(), String> {
        diskutil(&["unmount", &volume.id]).map(drop)
    }

    fn unlock(&self, volume: &Volume, password: &Secret) -> Result<(), String> {
        let arguments = ["apfs", "unlockVolume", &volume.id, "-stdinpassphrase"];
        let ran = run(DISKUTIL, &arguments, Some(&password.0))?;
        ran.error.map_or(Ok(()), Err)
    }

    fn lock(&self, volume: &Volume) -> Result<(), String> {
        diskutil(&["apfs", "lockVolume", &volume.id]).map(drop)
    }

    fn eject(&self, disk: &Disk) -> Result<(), String> {
        diskutil(&["eject", &disk.id]).map(drop)
    }

    fn check(&self, volume: &Volume) -> Result<bool, String> {
        verdict(run(DISKUTIL, &["verifyVolume", &volume.id], None)?)
    }

    fn repair(&self, volume: &Volume) -> Result<bool, String> {
        verdict(run(DISKUTIL, &["repairVolume", &volume.id], None)?)
    }

    fn rename(&self, volume: &Volume, name: &str) -> Result<(), String> {
        diskutil(&["rename", &volume.id, name]).map(drop)
    }

    fn erase_disk(
        &self,
        disk: &Disk,
        scheme: Scheme,
        format: &Format,
        name: &str,
    ) -> Result<(), String> {
        let table = match scheme {
            Scheme::Gpt => "GPT",
            Scheme::Mbr => "MBR",
        };
        let name = volume_name(name, format);
        diskutil(&["eraseDisk", format_name(format), &name, table, &disk.id]).map(drop)
    }

    fn erase_volume(
        &self,
        disk: &Disk,
        volume: &Volume,
        format: &Format,
        name: &str,
    ) -> Result<(), String> {
        remove_container(disk, volume)?;
        let name = volume_name(name, format);
        diskutil(&["eraseVolume", format_name(format), &name, &volume.id]).map(drop)
    }

    fn delete(&self, disk: &Disk, volume: &Volume) -> Result<(), String> {
        remove_container(disk, volume)?;
        diskutil(&["eraseVolume", "free", "free", &volume.id]).map(drop)
    }

    fn add(
        &self,
        disk: &Disk,
        offset: u64,
        size: u64,
        format: &Format,
        name: &str,
    ) -> Result<(), String> {
        let name = volume_name(name, format);
        // It goes into the free space after another one, or into the first of the disk.
        let before = disk.partitions().into_iter().rfind(|v| v.end() <= offset);
        let after = before.map_or(&disk.id, |v| &v.id);
        let size = format!("{size}B");
        diskutil(&["addPartition", after, format_name(format), &name, &size]).map(drop)
    }

    fn resize(&self, _: &Disk, volume: &Volume, size: u64) -> Result<(), String> {
        let size = format!("{size}B");
        match &*volume.format {
            "apfs" => diskutil(&["apfs", "resizeContainer", &volume.id, &size]).map(drop),
            _ => diskutil(&["resizeVolume", &volume.id, &size]).map(drop),
        }
    }

    fn read(&self, disk: &Disk, volume: Option<&Volume>) -> Result<Box<dyn Read + Send>, String> {
        let device = volume.map_or(&disk.device, |v| &v.device);
        if let Ok(file) = File::open(device) {
            return Ok(Box::new(file));
        }
        let mut child = authopen(&[device.as_str()], Stdio::null(), Stdio::piped())?;
        let out = child
            .stdout
            .take()
            .ok_or(tr!("“authopen” has no output."))?;
        Ok(Box::new(Reading(Ending(child), out)))
    }

    fn write(&self, disk: &Disk, volume: Option<&Volume>) -> Result<Box<dyn Sink>, String> {
        let device = volume.map_or(&disk.device, |v| &v.device);
        if let Ok(file) = OpenOptions::new().write(true).open(device) {
            return Ok(Box::new(Direct(file)));
        }
        let arguments = ["-w", device.as_str()];
        let mut child = authopen(&arguments, Stdio::piped(), Stdio::null())?;
        let input = child.stdin.take().ok_or(tr!("“authopen” has no input."))?;
        Ok(Box::new(Writing(Ending(child), Some(input))))
    }

    fn attach(&self, path: &Path) -> Result<String, String> {
        let start = ["attach", "-readonly", "-plist"].map(OsStr::new);
        let arguments = [&start[..], &[path.as_os_str()]].concat();
        let ran = run(HDIUTIL, &arguments, None)?;
        if let Some(error) = ran.error {
            return Err(error);
        }
        let all = Plist::parse(&ran.out).ok_or(tr!(
            "The answer of “{name}” couldn’t be read.",
            name = "hdiutil"
        ))?;
        // The first one is all of it, and the shortest.
        let entities = all.list("system-entities").iter();
        let devices = entities.map(|e| e.text("dev-entry"));
        devices
            .filter(|d| !d.is_empty())
            .min_by_key(String::len)
            .ok_or_else(|| tr!("There is nothing in this image that can be opened.").to_owned())
    }
}

/// A container and its volumes have to go before something else can be in its partition.
fn remove_container(disk: &Disk, partition: &Volume) -> Result<(), String> {
    let mut all = disk.volumes.iter();
    let is_one = partition.is_partition
        && (partition.format == "apfs" || all.any(|v| v.container.as_ref() == Some(&partition.id)));
    match is_one {
        true => diskutil(&["apfs", "deleteContainer", &partition.id]).map(drop),
        false => Ok(()),
    }
}

// -- The bytes of a disk -------------------------------------------------------

fn authopen(arguments: &[&str], input: Stdio, output: Stdio) -> Result<Child, String> {
    let mut command = Command::new(AUTHOPEN);
    command.args(arguments).stdin(input).stdout(output);
    let child = command.stderr(Stdio::inherit()).spawn();
    child.map_err(|e| {
        tr!(
            "“{name}” couldn’t be started: {error}",
            name = "authopen",
            error = e
        )
    })
}

/// It doesn't go on without us.
struct Ending(Child);

impl Drop for Ending {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

struct Reading(#[allow(dead_code)] Ending, ChildStdout);

impl Read for Reading {
    fn read(&mut self, data: &mut [u8]) -> io::Result<usize> {
        self.1.read(data)
    }
}

struct Direct(File);

impl Write for Direct {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.0.write(data)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

impl Sink for Direct {
    fn finish(self: Box<Self>) -> Result<(), String> {
        let end = self.0.sync_all();
        end.map_err(|e| tr!("Writing failed: {error}", error = e))
    }
}

struct Writing(Ending, Option<ChildStdin>);

impl Write for Writing {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        match &mut self.1 {
            Some(input) => input.write(data),
            None => Err(io::ErrorKind::BrokenPipe.into()),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Sink for Writing {
    fn finish(mut self: Box<Self>) -> Result<(), String> {
        // That is the end for it.
        self.1 = None;
        match (self.0).0.wait() {
            Ok(status) if status.success() => Ok(()),
            _ => Err(tr!("macOS didn’t write everything to the disk.").to_owned()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Part;

    fn dict(all: &[(&str, Plist)]) -> Plist {
        let all = all.iter().map(|(n, v)| ((*n).to_owned(), v.clone()));
        Plist::Dict(all.collect())
    }

    fn text(text: &str) -> Plist {
        Plist::Text(text.to_owned())
    }

    const GB: u64 = 1_000_000_000;

    /// A Mac with the system in a container, and a stick with two partitions
    fn answers() -> Answers {
        let part = |id: &str, content: &str| {
            dict(&[("DeviceIdentifier", text(id)), ("Content", text(content))])
        };
        let volume = |id: &str, name: &str, used: u64, mount: &str| {
            dict(&[
                ("DeviceIdentifier", text(id)),
                ("VolumeName", text(name)),
                ("CapacityInUse", Plist::Integer(used * GB)),
                (
                    "MountedSnapshots",
                    Plist::Array(vec![dict(&[("SnapshotMountPoint", text(mount))])]),
                ),
            ])
        };
        let disk = |id: &str, parts: Vec<Plist>| {
            dict(&[
                ("DeviceIdentifier", text(id)),
                ("Content", text("GUID_partition_scheme")),
                ("Partitions", Plist::Array(parts)),
            ])
        };
        let store = dict(&[("DeviceIdentifier", text("disk0s2"))]);
        let container = dict(&[
            ("DeviceIdentifier", text("disk3")),
            ("APFSPhysicalStores", Plist::Array(vec![store])),
            (
                "APFSVolumes",
                Plist::Array(vec![
                    volume("disk3s1", "Macintosh HD", 10, "/"),
                    volume("disk3s5", "Data", 300, ""),
                ]),
            ),
        ]);
        let list = dict(&[(
            "AllDisksAndPartitions",
            Plist::Array(vec![
                disk(
                    "disk0",
                    vec![
                        part("disk0s1", "Apple_APFS_ISC"),
                        part("disk0s2", "Apple_APFS"),
                    ],
                ),
                container,
                disk(
                    "disk4",
                    vec![
                        part("disk4s1", "EFI"),
                        part("disk4s2", "Microsoft Basic Data"),
                    ],
                ),
            ]),
        )]);
        let info = |size: u64, more: &[(&str, Plist)]| {
            let mut all = vec![("TotalSize", Plist::Integer(size * GB))];
            all.extend(more.iter().cloned());
            dict(&all)
        };
        let yes = Plist::Bool(true);
        let at = |mb: u64| {
            (
                "PartitionMapPartitionOffset",
                Plist::Integer(mb * 1_048_576),
            )
        };
        let infos = [
            (
                "disk0",
                info(
                    500,
                    &[
                        ("Internal", yes.clone()),
                        ("MediaName", text("APPLE SSD")),
                        ("WritableMedia", yes.clone()),
                        ("SMARTStatus", text("Verified")),
                    ],
                ),
            ),
            ("disk0s1", info(1, &[at(1)])),
            ("disk0s2", info(499, &[at(1000)])),
            (
                "disk3",
                info(
                    499,
                    &[
                        ("APFSContainerSize", Plist::Integer(499 * GB)),
                        ("APFSContainerFree", Plist::Integer(180 * GB)),
                    ],
                ),
            ),
            ("disk3s1", info(499, &[("FilesystemType", text("apfs"))])),
            (
                "disk3s5",
                info(
                    499,
                    &[
                        ("FilesystemType", text("apfs")),
                        ("MountPoint", text("/System/Volumes/Data")),
                    ],
                ),
            ),
            (
                "disk4",
                info(
                    64,
                    &[
                        ("BusProtocol", text("USB")),
                        ("MediaName", text("Stick")),
                        ("WritableMedia", yes),
                        ("Ejectable", Plist::Bool(true)),
                    ],
                ),
            ),
            ("disk4s1", info(1, &[at(1)])),
            (
                "disk4s2",
                info(
                    30,
                    &[
                        at(1000),
                        ("FilesystemType", text("msdos")),
                        ("VolumeName", text("STICK")),
                        ("MountPoint", text("/Volumes/STICK")),
                        ("FreeSpace", Plist::Integer(20 * GB)),
                    ],
                ),
            ),
        ];
        let infos = infos.into_iter().map(|(id, info)| (id.to_owned(), info));
        Answers {
            list: Some(list),
            infos: infos.collect(),
            ..Answers::default()
        }
    }

    #[test]
    fn a_mac() {
        let disks = answers().disks("/Users/ana");
        let [inside, stick] = &disks[..] else {
            panic!("{disks:?}");
        };
        assert!(inside.is_system && inside.volumes.iter().all(|v| v.is_system));
        assert_eq!((inside.title(), inside.health), ("APPLE SSD", Health::Good));
        let names: Vec<_> = inside.volumes.iter().map(Volume::title).collect();
        let all = [
            "iBoot System Container",
            "APFS Container",
            "Macintosh HD",
            "Data",
        ];
        assert_eq!(names, all);
        assert_eq!(inside.volumes[1].used, Some(319 * GB));
        assert_eq!(inside.volumes[3].container.as_deref(), Some("disk0s2"));
        assert_eq!(inside.partitions().len(), 2);
        assert!(!stick.is_system && stick.can_eject);
        assert_eq!(
            (stick.place, stick.scheme),
            (Place::External, Some(Scheme::Gpt))
        );
        let data = &stick.volumes[1];
        assert_eq!((&*data.name, &*data.format), ("STICK", "vfat"));
        assert_eq!(data.used, Some(10 * GB));
        assert!(stick.volumes[0].is_minor);
        assert!(matches!(stick.parts().last(), Some(Part::Free { .. })));
    }

    #[test]
    fn started_from_the_stick() {
        // Someone's home folder is there.
        let disks = answers().disks("/Volumes/STICK/ana");
        assert!(disks[1].is_system);
        assert!(!is_system_mount("/Volumes/STICK", "/Volumes/STICK2/ana"));
        // Nobody knows where the system is.
        let mut answers = answers();
        let Some(Plist::Dict(list)) = &mut answers.list else {
            panic!();
        };
        let Some(Plist::Array(all)) = list.get_mut("AllDisksAndPartitions") else {
            panic!();
        };
        all.remove(1);
        let disks = answers.disks("/Users/ana");
        assert!(disks[0].is_system && !disks[1].is_system);
    }

    #[test]
    fn locked_volumes() {
        let mut answers = answers();
        let volume = dict(&[
            ("DeviceIdentifier", text("disk3s5")),
            ("Locked", Plist::Bool(true)),
        ]);
        let container = dict(&[("Volumes", Plist::Array(vec![volume]))]);
        answers.apfs = Some(dict(&[("Containers", Plist::Array(vec![container]))]));
        assert_eq!(answers.disks("/")[0].volumes[3].lock, Lock::Locked);
    }

    #[test]
    fn what_a_check_says() {
        let ran = |out: &str, error: Option<&str>| Ran {
            out: out.as_bytes().to_vec(),
            error: error.map(str::to_owned),
        };
        assert_eq!(verdict(ran("The volume appears to be OK", None)), Ok(true));
        let damaged = "The volume Stick was found corrupt and needs to be repaired";
        assert_eq!(verdict(ran(damaged, Some("Error: -69845"))), Ok(false));
        let error = "Error starting file system verification";
        assert_eq!(verdict(ran("", Some(error))), Err(error.into()));
        assert_eq!(last_line(b"a\n b \n\n").as_deref(), Some("b"));
    }
}
