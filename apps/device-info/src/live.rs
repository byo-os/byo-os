//! What changes all the time, and is asked for the same way on all systems.

use std::collections::BTreeMap;

use byo_kit::formats;
use byo_kit::{tr, tr_later, trc_later};

use crate::model::{Group, celsius, duration, hertz, memory, of, percent};

#[derive(Debug, Clone, Default)]
pub struct Disk {
    pub name: String,
    /// Where it is among the files
    pub mount: String,
    pub format: String,
    pub total: u64,
    pub available: u64,
    pub is_removable: bool,
    pub is_read_only: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Traffic {
    pub addresses: Vec<String>,
    pub hardware: Option<String>,
    pub received: u64,
    pub sent: u64,
}

#[derive(Debug, Clone, Default)]
pub struct Live {
    pub host: String,
    pub uptime: u64,
    /// How busy each core is, from 0 to 1. Nobody knows that at first.
    pub cores: Vec<f64>,
    /// In Hz, and 0 if it isn't known
    pub speeds: Vec<u64>,
    /// How many programs wanted to run at once in the last 1, 5 and 15 minutes
    pub load: [f64; 3],
    pub memory: u64,
    pub used: u64,
    pub swap: u64,
    pub used_swap: u64,
    pub disks: Vec<Disk>,
    pub networks: BTreeMap<String, Traffic>,
    pub temperatures: Vec<(String, f64)>,
}

impl Live {
    /// How busy all of the processor is
    pub fn activity(&self) -> Group {
        let count = self.cores.len();
        let all = (count > 0).then(|| self.cores.iter().sum::<f64>() / count as f64);
        let load = self.load.map(|l| formats::fixed(l, 2));
        let has_load = self.load.iter().any(|l| *l > 0.0);
        // Translators: How busy the processor is
        Group::new(tr_later!("Activity"))
            // Translators: The share that is used, in percent
            .bar(tr_later!("usage", "In use"), all.map(percent), all)
            .row(
                tr_later!("Load average (1, 5, 15 min)"),
                has_load.then(|| load.join(", ")),
            )
    }

    pub fn each_core(&self) -> Group {
        let count = self.cores.len().max(self.speeds.len());
        (0..count).fold(Group::new(tr_later!("Core usage")), |group, i| {
            let share = self.cores.get(i).copied();
            let speed = self.speeds.get(i).copied().filter(|s| *s > 0);
            let parts = [speed.map(hertz), share.map(percent)];
            let parts: Vec<_> = parts.into_iter().flatten().collect();
            group.bar(
                tr!("Core {number}", number = i + 1),
                parts.join(", "),
                share,
            )
        })
    }

    pub fn in_memory(&self) -> Group {
        let share = |part: u64, all: u64| (all > 0).then_some(part as f64 / all as f64);
        let of = |part: u64, all: u64| of(memory(part), memory(all));
        let free = self.memory.saturating_sub(self.used);
        let has_swap = self.swap > 0;
        Group::new(tr_later!("Usage"))
            .bar(
                // Translators: How much memory is used
                tr_later!("memory", "In use"),
                (self.memory > 0).then(|| of(self.used, self.memory)),
                share(self.used, self.memory),
            )
            .row(
                tr_later!("Available"),
                (self.memory > 0).then(|| memory(free)),
            )
            .bar(
                tr_later!("Swap in use"),
                has_swap.then(|| of(self.used_swap, self.swap)),
                share(self.used_swap, self.swap),
            )
    }

    pub fn up(&self) -> Option<String> {
        (self.uptime > 0).then(|| duration(self.uptime))
    }

    /// What is on disks, without what only looks like one. `name` is what to call it.
    pub fn volumes(&self, name: impl Fn(&Disk) -> String) -> Vec<Group> {
        let mut disks: Vec<&Disk> = self.disks.iter().filter(|d| is_volume(d)).collect();
        disks.sort_by_key(|d| (d.mount.len(), &d.mount));
        // The same can be in several places, such as for containers.
        let mut seen: Vec<(String, u64, u64)> = Vec::new();
        disks.retain(|d| {
            let disk = (d.name.clone(), d.total, d.available);
            let is_new = !seen.contains(&disk);
            seen.push(disk);
            is_new
        });
        let volumes = disks.into_iter().map(|disk| {
            let used = disk.total.saturating_sub(disk.available);
            let kind = match (disk.is_removable, disk.is_read_only) {
                (true, true) => tr!("Removable, read-only"),
                // Translators: About a disk, such as a USB stick
                (true, false) => tr!("Removable"),
                // Translators: About a disk
                (false, true) => tr!("Read-only"),
                (false, false) => "",
            };
            let title = name(disk);
            // On a Mac, it is the same.
            let device = Some(disk.name.clone()).filter(|d| *d != title);
            Group::new(title)
                .bar(
                    // Translators: How much space on a disk is used
                    tr_later!("memory", "In use"),
                    formats::part(used, disk.total),
                    Some(used as f64 / disk.total as f64),
                )
                .row(tr_later!("Available"), formats::bytes(disk.available))
                .row(trc_later!("file system", "Format"), disk.format.clone())
                .row(tr_later!("Device"), device)
                .row(tr_later!("Mount point"), disk.mount.clone())
                .row(tr_later!("Kind"), kind.to_owned())
        });
        volumes.collect()
    }

    pub fn warmth(&self) -> Group {
        let known = self.temperatures.iter();
        known.fold(
            Group::new(tr_later!("Temperatures")),
            |group, (name, degrees)| group.row(name.clone(), celsius(*degrees)),
        )
    }
}

fn is_volume(disk: &Disk) -> bool {
    let is_made_up = matches!(
        &*disk.format,
        "tmpfs" | "devtmpfs" | "squashfs" | "efivarfs" | "ramfs" | "overlay" | "autofs" | "devfs"
    );
    // On a Mac, all of these share their space with what is in `/`.
    let is_part = disk.mount.starts_with("/System/Volumes/");
    disk.total > 0 && (!is_made_up || disk.mount == "/") && !is_part
}
