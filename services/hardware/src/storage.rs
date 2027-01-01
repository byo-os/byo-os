//! How full disks are, from `df`, which Linux and macOS both have.

use byo_kit::out::{clean, flag, val};

use crate::Shown;
use crate::run::ask;

#[derive(Debug, PartialEq)]
struct Disk {
    device: String,
    /// In bytes
    size: u64,
    free: u64,
    place: String,
}

/// `df -kP` has one line for each: `/dev/sda2  1000  600  400  60% /mnt/My disk`
fn read(text: &str) -> Vec<Disk> {
    let one = |line: &str| {
        let mut rest = line;
        let mut next = || {
            let (word, after) = rest.trim_start().split_once(char::is_whitespace)?;
            rest = after;
            Some(word)
        };
        let device = next()?.to_owned();
        let mut number = || next()?.parse::<u64>().ok()?.checked_mul(1024);
        let (size, _, free) = (number()?, number()?, number()?);
        next()?.strip_suffix('%')?;
        Some(Disk {
            device,
            size,
            free,
            place: rest.trim_start().to_owned(),
        })
    };
    text.lines().filter_map(one).collect()
}

/// Those that people know: the one of the system, and what was connected
fn is_shown(disk: &Disk) -> bool {
    let hidden = [
        "/boot",
        "/efi",
        "/snap/",
        "/System/Volumes/",
        "/var/snap/",
        "/private/",
    ];
    let is_hidden = hidden.iter().any(|h| disk.place.starts_with(h));
    let is_device = disk.device.starts_with("/dev/") && !disk.device.starts_with("/dev/loop");
    // Containers and live systems have something else as their first one.
    disk.size > 0 && !is_hidden && (is_device || disk.place == "/")
}

fn show(disks: Vec<Disk>) -> Vec<Shown> {
    let mut disks: Vec<Disk> = disks.into_iter().filter(is_shown).collect();
    disks.sort_by_key(|d| (d.place != "/", d.place.clone()));
    // Folders can be volumes of the same disk, which are as full.
    let mut seen = Vec::new();
    disks.retain(|d| {
        let key = (d.device.clone(), d.size, d.free);
        let is_new = !seen.contains(&key);
        seen.push(key);
        is_new
    });
    let one = |(i, disk): (usize, Disk)| {
        let is_system = disk.place == "/";
        let name = disk.place.rsplit('/').next().unwrap_or_default();
        let mut props = vec![
            val(
                "name",
                if is_system {
                    // Translators: The disk with the system on it
                    byo_kit::trc!("disk", "System").to_owned()
                } else {
                    clean(name, 100)
                },
            ),
            val("path", &*disk.place),
            val("size", disk.size.to_string()),
            // Others only want to hear about it if it is something else for people, too.
            val("free", (disk.free >> 24 << 24).to_string()),
        ];
        props.extend(is_system.then(|| flag("system")));
        ("storage", format!("storage-{i}"), props)
    };
    disks.into_iter().enumerate().map(one).collect()
}

/// It doesn't ask those of other computers, as that could take forever.
pub fn look() -> Vec<Shown> {
    show(read(&ask("df", &["-l", "-k", "-P"]).unwrap_or_default()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use byo_kit::props::get;

    #[test]
    fn how_full_they_are() {
        let text = "Filesystem 1024-blocks Used Available Capacity Mounted on\n\
            tmpfs 100 1 99 1% /run\n\
            /dev/sda2 1000000 600000 400000 60% /\n\
            /dev/sda2 1000000 600000 400000 60% /home\n\
            /dev/sda1 1000 600 400 60% /boot/efi\n\
            /dev/sdb1 2000 1000 1000 50% /media/ana/My disk\n";
        let all = show(read(text));
        assert_eq!(all.len(), 2, "{all:?}");
        assert_eq!(get(&all[0].2, "name"), Some("System"));
        assert_eq!(get(&all[0].2, "size"), Some("1024000000"));
        assert_eq!(get(&all[0].2, "free"), Some("402653184"));
        assert_eq!(get(&all[1].2, "name"), Some("My disk"));
        assert_eq!(get(&all[1].2, "path"), Some("/media/ana/My disk"));
    }
}
