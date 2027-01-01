//! What the computer is made of, and what its disks and networks have done, from the files of Linux and
//! from `sysctl` on a Mac.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use crate::words::describe_size;
use byo_kit::{formats, tr};

/// What it is called and what it is
pub type Fact = (String, String);

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Chip {
    pub name: String,
    pub facts: Vec<Fact>,
}

/// A disk with everything that is on it
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Disk {
    pub name: String,
    pub model: String,
    /// `SSD` or `Hard disk`, if that is known
    pub kind: String,
    pub size: u64,
    /// In bytes, ever
    pub read: u64,
    pub written: u64,
    /// For how many milliseconds it was busy, ever
    pub busy: Option<u64>,
    /// Where one finds what is on it, or empty if that is nowhere
    pub mount: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Network {
    pub name: String,
    /// `Wi-Fi` or `Ethernet`, or just `Network`
    pub kind: &'static str,
    /// Of the computer in it
    pub addresses: Vec<String>,
    pub hardware: String,
    pub received: u64,
    pub sent: u64,
}

fn fact(label: &str, value: impl ToString) -> Fact {
    (label.to_owned(), value.to_string())
}

fn read(root: &Path, path: &str) -> Option<String> {
    let text = std::fs::read_to_string(root.join(path)).ok()?;
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

fn list(root: &Path, path: &str) -> Vec<String> {
    let entries = std::fs::read_dir(root.join(path)).into_iter().flatten();
    let names = entries
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok());
    let mut names: Vec<String> = names.collect();
    names.sort();
    names
}

/// Whether it is such as `cpu12`, and not `cpufreq`
fn is_numbered(name: &str, start: &str) -> bool {
    let number = name.strip_prefix(start);
    number.is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// Everyone counts these with 1024.
fn describe_cache(bytes: u64) -> String {
    let kilobytes = bytes as f64 / 1024.0;
    match kilobytes {
        k if k < 1024.0 => tr!("{size} KB", size = formats::number(k, 0)),
        k if (k / 1024.0).fract() < 0.05 => tr!("{size} MB", size = formats::number(k / 1024.0, 0)),
        k => tr!("{size} MB", size = formats::number(k / 1024.0, 1)),
    }
}

/// `512K` in bytes
fn parse_cache(text: &str) -> Option<u64> {
    let (number, factor) = match text.strip_suffix('K') {
        Some(number) => (number, 1024),
        None => match text.strip_suffix('M') {
            Some(number) => (number, 1024 * 1024),
            None => (text, 1),
        },
    };
    Some(number.parse::<u64>().ok()? * factor)
}

/// From the files of Linux, which are in `root`
pub fn chip_of_files(root: &Path) -> Vec<Fact> {
    const CPUS: &str = "sys/devices/system/cpu";
    let cpus = list(root, CPUS);
    let cpus: Vec<_> = cpus.iter().filter(|c| is_numbered(c, "cpu")).collect();
    let mut sockets = BTreeSet::new();
    let mut cores = BTreeSet::new();
    // Several share one, so each only counts once.
    let mut seen = BTreeSet::new();
    let mut caches: BTreeMap<String, u64> = BTreeMap::new();
    for cpu in &cpus {
        let topology = |name: &str| read(root, &format!("{CPUS}/{cpu}/topology/{name}"));
        if let Some(socket) = topology("physical_package_id") {
            cores.extend(topology("core_id").map(|core| (socket.clone(), core)));
            sockets.insert(socket);
        }
        for index in list(root, &format!("{CPUS}/{cpu}/cache")) {
            let get = |name: &str| read(root, &format!("{CPUS}/{cpu}/cache/{index}/{name}"));
            let (Some(level), Some(size)) = (get("level"), get("size")) else {
                continue;
            };
            let who = get("shared_cpu_list").unwrap_or_default();
            let size = parse_cache(&size).unwrap_or(0);
            if seen.insert((level.clone(), get("type"), who)) {
                *caches.entry(level).or_default() += size;
            }
        }
    }
    let mut facts = Vec::new();
    if !sockets.is_empty() {
        // Translators: Places for processors on the board of the computer, not network connections
        facts.push(fact(tr!("Sockets"), sockets.len()));
    }
    if !cores.is_empty() {
        facts.push(fact(tr!("Cores"), cores.len()));
    }
    if !cpus.is_empty() {
        facts.push(fact(tr!("Logical processors"), cpus.len()));
    }
    let caches = caches.iter().filter(|(_, size)| **size > 0);
    facts.extend(caches.map(|(l, size)| (tr!("L{level} cache", level = l), describe_cache(*size))));
    facts
}

/// From what `sysctl hw` says
pub fn chip_of_sysctl(text: &str) -> Vec<Fact> {
    let values: BTreeMap<&str, &str> = text.lines().filter_map(|l| l.split_once(": ")).collect();
    let get = |name: &str| values.get(name).copied().filter(|v| *v != "0");
    let mut facts = Vec::new();
    let mut add = |label: &str, value: Option<&str>| {
        facts.extend(value.map(|v| fact(label, v)));
    };
    add(tr!("Sockets"), get("hw.packages"));
    add(tr!("Cores"), get("hw.physicalcpu"));
    // Those of different kinds
    for level in ["hw.perflevel0", "hw.perflevel1"] {
        if let Some(name) = get(&format!("{level}.name")) {
            let label = match name {
                "Performance" => tr!("Performance cores").to_owned(),
                "Efficiency" => tr!("Efficiency cores").to_owned(),
                // Translators: {name} is a kind of core of the processor, such as Performance or Efficiency
                name => tr!("{name} cores", name),
            };
            add(&label, get(&format!("{level}.physicalcpu")));
        }
    }
    add(tr!("Logical processors"), get("hw.logicalcpu"));
    let number = |name: &str| get(name).and_then(|v| v.parse::<u64>().ok());
    // What there is for one of the most important cores, as they aren't all the same.
    let size = |name: &str| {
        let own = number(&format!("hw.perflevel0.{name}"));
        own.or_else(|| number(&format!("hw.{name}")))
    };
    let first = size("l1icachesize")
        .zip(size("l1dcachesize"))
        .map(|(a, b)| a + b);
    for (label, value) in [
        (tr!("L1 cache per core"), first),
        (tr!("L2 cache"), size("l2cachesize")),
        (tr!("L3 cache"), size("l3cachesize")),
    ] {
        add(label, value.map(describe_cache).as_deref());
    }
    facts
}

/// More about the memory, from `/proc/meminfo`
pub fn memory_of(text: &str) -> Vec<Fact> {
    let get = |name: &str| {
        let mut lines = text.lines().filter_map(|l| l.split_once(':'));
        let value = lines.find(|(n, _)| *n == name)?.1;
        let value = value.trim().strip_suffix("kB")?.trim();
        Some(value.parse::<f64>().ok()? * 1024.0)
    };
    let cached = get("Cached").map(|c| c + get("SReclaimable").unwrap_or(0.0));
    let committed = get("Committed_AS");
    // Translators: An amount of memory
    let facts = [(tr!("Cached"), cached), (tr!("Committed"), committed)];
    let facts = facts
        .into_iter()
        .filter_map(|(label, v)| Some(fact(label, describe_size(v?))));
    facts.collect()
}

/// Whole disks from `/proc/diskstats`, without their parts and what is only made of files or memory
pub fn disks_of(text: &str, mounts: &str, root: &Path) -> Vec<Disk> {
    const NO_DISKS: [&str; 7] = ["loop", "ram", "zram", "sr", "fd", "dm-", "md"];
    let mounts = mounts_of(mounts, root);
    let disks = text.lines().filter_map(|line| {
        let words: Vec<&str> = line.split_whitespace().collect();
        let name = *words.get(2)?;
        let folder = format!("sys/block/{name}");
        // Only whole ones are there.
        if NO_DISKS.iter().any(|n| name.starts_with(n)) || !root.join(&folder).is_dir() {
            return None;
        }
        let number = |at: usize| words.get(at)?.parse::<u64>().ok();
        let get = |file: &str| read(root, &format!("{folder}/{file}"));
        let count = |file: &str| get(file)?.parse::<u64>().ok();
        let kind = match get("queue/rotational").as_deref() {
            // Those of virtual computers often say that they turn.
            _ if name.starts_with("vd") || name.starts_with("xvd") => tr!("Virtual disk"),
            Some("0") => "SSD",
            Some("1") => tr!("Hard disk"),
            _ => "",
        };
        // Here, a sector always has 512 bytes.
        Some(Disk {
            name: name.to_owned(),
            model: get("device/model").unwrap_or_default(),
            kind: kind.to_owned(),
            size: count("size").unwrap_or(0) * 512,
            read: number(5)? * 512,
            written: number(9)? * 512,
            busy: number(12),
            mount: mount_of(name, &mounts, root),
        })
    });
    // Neither card readers without a card, nor those of virtual computers that nothing is on
    let is_used = |d: &Disk| d.read > 0 || d.written > 0 || !d.mount.is_empty();
    disks.filter(|d| d.size > 0 && is_used(d)).collect()
}

/// Which partitions are where, from `/proc/self/mounts`
fn mounts_of(text: &str, root: &Path) -> Vec<(String, String)> {
    let mounts = text.lines().filter_map(|line| {
        let mut words = line.split(' ');
        let device = words.next()?.strip_prefix("/dev/")?;
        // Spaces are written like this there.
        Some((device, words.next()?.replace("\\040", " ")))
    });
    let mounts = mounts.flat_map(|(device, place)| {
        let device = match device.strip_prefix("mapper/") {
            Some(name) => mapped(name, root),
            None => Some(device.to_owned()),
        };
        let parts = device.map_or(Vec::new(), |d| below(&d, root, 4));
        parts.into_iter().map(move |part| (part, place.clone()))
    });
    mounts.collect()
}

/// What an encrypted or logical volume is called by the kernel, such as `dm-0`
fn mapped(name: &str, root: &Path) -> Option<String> {
    let devices = std::fs::read_dir(root.join("sys/block")).ok()?;
    let mut devices = devices
        .flatten()
        .filter_map(|d| d.file_name().into_string().ok());
    devices.find(|d| read(root, &format!("sys/block/{d}/dm/name")).as_deref() == Some(name))
}

/// The partitions that a volume is made of, or itself if it isn't made of any
fn below(device: &str, root: &Path, levels: usize) -> Vec<String> {
    let parts = std::fs::read_dir(root.join(format!("sys/block/{device}/slaves")));
    let parts = parts.into_iter().flatten().flatten();
    let parts: Vec<_> = parts
        .filter_map(|p| p.file_name().into_string().ok())
        .collect();
    if parts.is_empty() || levels == 0 {
        return vec![device.to_owned()];
    }
    let parts = parts.iter().flat_map(|part| below(part, root, levels - 1));
    parts.collect()
}

/// The place that says most about a disk: the shortest, as others are often inside it
fn mount_of(disk: &str, mounts: &[(String, String)], root: &Path) -> String {
    let is_on = |part: &str| {
        let folder = root.join(format!("sys/block/{disk}/{part}"));
        part == disk || (part.starts_with(disk) && folder.is_dir())
    };
    let places = mounts.iter().filter(|(part, _)| is_on(part));
    let place = places.map(|(_, place)| place).min_by_key(|p| p.len());
    place.cloned().unwrap_or_default()
}

/// Networks that only pass on what goes through others, or that never leave the computer
pub fn is_virtual(name: &str) -> bool {
    const STARTS: [&str; 16] = [
        "lo", "veth", "docker", "br-", "bridge", "virbr", "vmnet", "tun", "tap", "utun", "wg",
        "awdl", "llw", "dummy", "anpi", "ap",
    ];
    STARTS.iter().any(|start| {
        let rest = name.strip_prefix(start);
        // `lo` and `lo0`, but not `local`
        let is_short = matches!(*start, "lo" | "ap");
        rest.is_some_and(|r| !is_short || r.bytes().all(|b| b.is_ascii_digit()))
    })
}

pub fn kind_of(network: &str, root: &Path) -> &'static str {
    let folder = root.join("sys/class/net").join(network);
    if folder.join("wireless").exists() || network.starts_with("wl") {
        "Wi-Fi"
    } else if folder.exists() {
        tr!("Ethernet")
    } else {
        tr!("Network")
    }
}

/// How many processes and threads there are
#[cfg(not(target_os = "macos"))]
pub fn count() -> Option<(usize, usize)> {
    let root = Path::new("/proc");
    let processes = list(root, "").iter().filter(|n| is_numbered(n, "")).count();
    let threads = threads_of(&read(root, "loadavg")?)?;
    Some((processes, threads))
}

/// `0.10 0.20 0.30 2/1234 999`
#[cfg(any(test, not(target_os = "macos")))]
fn threads_of(load: &str) -> Option<usize> {
    let counts = load.split_whitespace().nth(3)?;
    counts.split_once('/')?.1.parse().ok()
}

#[cfg(target_os = "macos")]
pub fn count() -> Option<(usize, usize)> {
    use std::sync::LazyLock;
    unsafe extern "C" {
        fn mach_host_self() -> u32;
        fn processor_set_default(host: u32, set: *mut u32) -> i32;
        fn processor_set_statistics(set: u32, kind: i32, info: *mut i32, count: *mut u32) -> i32;
    }
    /// `PROCESSOR_SET_LOAD_INFO`: tasks, threads, and two about the load
    const LOAD: i32 = 4;
    static SET: LazyLock<Option<u32>> = LazyLock::new(|| {
        let mut set = 0;
        // SAFETY: It only writes the name of a port.
        let result = unsafe { processor_set_default(mach_host_self(), &raw mut set) };
        (result == 0).then_some(set)
    });
    let mut info = [0i32; 4];
    let mut length = info.len() as u32;
    let set = (*SET)?;
    // SAFETY: It writes at most `length` numbers.
    let result = unsafe { processor_set_statistics(set, LOAD, info.as_mut_ptr(), &raw mut length) };
    let [tasks, threads, ..] = info.map(|n| usize::try_from(n).unwrap_or(0));
    (result == 0 && tasks > 0).then_some((tasks, threads))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Files in a folder of their own
    struct Files(std::path::PathBuf);

    impl Files {
        fn new(name: &str, files: &[(&str, &str)]) -> Self {
            let name = format!("byo-task-manager-{name}-{}", std::process::id());
            let root = std::env::temp_dir().join(name);
            for (path, text) in files {
                let path = root.join(path);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, text).unwrap();
            }
            Self(root)
        }
    }

    impl Drop for Files {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn show(facts: &[Fact]) -> Vec<String> {
        facts.iter().map(|(l, v)| format!("{l}={v}")).collect()
    }

    #[test]
    fn chips() {
        let mut files = Vec::new();
        for (cpu, core) in [(0, 0), (1, 0), (2, 1), (3, 1)] {
            let cpu = format!("sys/devices/system/cpu/cpu{cpu}");
            let who = if core == 0 { "0-1" } else { "2-3" };
            files.push((format!("{cpu}/topology/physical_package_id"), "0\n"));
            let number = if core == 0 { "0\n" } else { "1\n" };
            files.push((format!("{cpu}/topology/core_id"), number));
            for (index, kind, level, size, who) in [
                (0, "Data", "1", "48K", who),
                (1, "Instruction", "1", "32K", who),
                (2, "Unified", "2", "1280K", who),
                (3, "Unified", "3", "24M", "0-3"),
            ] {
                let index = format!("{cpu}/cache/index{index}");
                files.push((format!("{index}/type"), kind));
                files.push((format!("{index}/level"), level));
                files.push((format!("{index}/size"), size));
                files.push((format!("{index}/shared_cpu_list"), who));
            }
        }
        files.push(("sys/devices/system/cpu/cpufreq/x".into(), "x"));
        let files: Vec<_> = files.iter().map(|(p, t)| (&**p, *t)).collect();
        let files = Files::new("chip", &files);
        let all = [
            "Sockets=1",
            "Cores=2",
            "Logical processors=4",
            "L1 cache=160 KB",
            "L2 cache=2.5 MB",
            "L3 cache=24 MB",
        ];
        assert_eq!(show(&chip_of_files(&files.0)), all);

        let text = "hw.packages: 1\nhw.physicalcpu: 8\nhw.logicalcpu: 8\nhw.l1icachesize: 131072
hw.l1dcachesize: 65536\nhw.l2cachesize: 4194304\nhw.perflevel0.name: Performance
hw.perflevel0.physicalcpu: 4\nhw.perflevel0.l1icachesize: 196608\nhw.perflevel0.l1dcachesize: 131072
hw.perflevel0.l2cachesize: 12582912\nhw.perflevel1.name: Efficiency\nhw.perflevel1.physicalcpu: 4";
        let all = [
            "Sockets=1",
            "Cores=8",
            "Performance cores=4",
            "Efficiency cores=4",
            "Logical processors=8",
            "L1 cache per core=320 KB",
            "L2 cache=12 MB",
        ];
        assert_eq!(show(&chip_of_sysctl(text)), all);
    }

    #[test]
    fn disks() {
        let files = Files::new(
            "disks",
            &[
                ("sys/block/nvme0n1/size", "2000\n"),
                ("sys/block/nvme0n1/device/model", "Fast one   \n"),
                ("sys/block/nvme0n1/queue/rotational", "0\n"),
                ("sys/block/sdb/size", "0\n"),
                ("sys/block/loop0/size", "10\n"),
                ("sys/block/vdb/size", "2000\n"),
                ("sys/block/vdc/size", "2000\n"),
                ("sys/block/nvme0n1/nvme0n1p1/partition", "1\n"),
                ("sys/block/nvme0n1/nvme0n1p2/partition", "2\n"),
                ("sys/block/dm-0/dm/name", "luks-1\n"),
                ("sys/block/dm-0/slaves/nvme0n1p2/partition", "2\n"),
            ],
        );
        let text = " 259 0 nvme0n1 10 0 100 5 20 0 40 9 0 70 14 0 0 0 0
 259 1 nvme0n1p1 10 0 100 5 20 0 40 9 0 70 14
   8 16 sdb 1 0 1 1 1 0 1 1 0 1 1
   7 0 loop0 1 0 1 1 1 0 1 1 0 1 1
 254 16 vdb 0 0 0 0 0 0 0 0 0 0 0
 254 32 vdc 0 0 0 0 0 0 0 0 0 0 0";
        let mounts = "proc /proc proc rw 0 0
/dev/nvme0n1p1 /boot vfat rw 0 0
/dev/mapper/luks-1 /home btrfs rw 0 0
/dev/mapper/luks-1 / btrfs rw 0 0
/dev/vdc /mnt/my\\040disk ext4 rw 0 0";
        let disk = Disk {
            name: "nvme0n1".into(),
            model: "Fast one".into(),
            kind: "SSD".into(),
            size: 1_024_000,
            read: 51_200,
            written: 20_480,
            busy: Some(70),
            mount: "/".into(),
        };
        let disks = disks_of(text, mounts, &files.0);
        assert_eq!(disks[0], disk);
        let others: Vec<_> = disks[1..].iter().map(|d| (&*d.name, &*d.mount)).collect();
        assert_eq!(others, [("vdc", "/mnt/my disk")], "nothing was ever on vdb");
    }

    #[test]
    fn networks() {
        for name in ["lo", "lo0", "veth12ab", "docker0", "utun3", "br-1f", "ap1"] {
            assert!(is_virtual(name), "{name}");
        }
        for name in ["en0", "eth0", "wlan0", "wlp3s0", "local"] {
            assert!(!is_virtual(name), "{name}");
        }
        assert_eq!(kind_of("wlp3s0", Path::new("/nowhere")), "Wi-Fi");
        assert_eq!(kind_of("en0", Path::new("/nowhere")), "Network");
    }

    #[test]
    fn memory_and_threads() {
        let text =
            "MemTotal: 100 kB\nCached:  1000 kB\nSReclaimable: 24 kB\nCommitted_AS: 5000 kB\n";
        assert_eq!(
            show(&memory_of(text)),
            ["Cached=1.0 MB", "Committed=5.1 MB"]
        );
        assert_eq!(threads_of("0.1 0.2 0.3 2/1234 99"), Some(1234));
        let (processes, threads) = count().unwrap();
        assert!(processes > 0 && threads > 0);
    }
}
