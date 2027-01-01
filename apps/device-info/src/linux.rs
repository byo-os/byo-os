//! What Linux says in `/sys`, `/proc` and a few other files. All of it is read from below a
//! folder, so that it can be tried out anywhere.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use byo_kit::find::compare_names;
use byo_kit::formats;
use byo_kit::{tr, tr_later, trc, trc_later, trn};

use crate::edid::Edid;
use crate::ids::{Ids, hex};
use crate::live::Live;
use crate::model::{Group, celsius, filled, hertz, memory, of, percent, rate};

pub struct Linux {
    root: PathBuf,
    pci: Ids,
    usb: Ids,
}

/// The value after a name, in files such as `/proc/cpuinfo` and `os-release`
fn line<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let mut lines = text.lines().filter_map(|l| l.split_once([':', '=']));
    let (_, value) = lines.find(|(n, _)| n.trim() == name)?;
    Some(value.trim().trim_matches('"')).filter(|v| !v.is_empty())
}

/// Manufacturers often leave these in.
fn is_filler(text: &str) -> bool {
    let text = text.to_lowercase();
    text.contains("o.e.m.")
        || text.contains("default string")
        || text.starts_with("system product name")
        || text.starts_with("system manufacturer")
        || text.starts_with("system version")
        || matches!(
            &*text,
            "none" | "n/a" | "not specified" | "not applicable" | "unknown" | "invalid" | "0"
        )
}

/// The name of a processor without what all of them have in it
fn plain_name(name: &str) -> String {
    let name = name.split('@').next().unwrap_or(name);
    let name = name.replace("(R)", "").replace("(TM)", "");
    let words = name.split_whitespace().filter(|w| *w != "CPU");
    words.collect::<Vec<_>>().join(" ")
}

/// How many are in a list such as `0-3,8`
fn count_of(list: &str) -> usize {
    let parts = list.split(',').filter_map(|part| {
        let (first, last) = part.split_once('-').unwrap_or((part, part));
        let (first, last): (usize, usize) = (first.parse().ok()?, last.parse().ok()?);
        Some((last + 1).saturating_sub(first))
    });
    parts.sum()
}

fn arm_core(maker: u32, part: u32) -> Option<&'static str> {
    Some(match (maker, part) {
        (0x41, 0xd03) => "Cortex-A53",
        (0x41, 0xd05) => "Cortex-A55",
        (0x41, 0xd07) => "Cortex-A57",
        (0x41, 0xd08) => "Cortex-A72",
        (0x41, 0xd09) => "Cortex-A73",
        (0x41, 0xd0a) => "Cortex-A75",
        (0x41, 0xd0b) => "Cortex-A76",
        (0x41, 0xd0c) => "Neoverse N1",
        (0x41, 0xd0d) => "Cortex-A77",
        (0x41, 0xd40) => "Neoverse V1",
        (0x41, 0xd41) => "Cortex-A78",
        (0x41, 0xd44) => "Cortex-X1",
        (0x41, 0xd46) => "Cortex-A510",
        (0x41, 0xd47) => "Cortex-A710",
        (0x41, 0xd48) => "Cortex-X2",
        (0x41, 0xd49) => "Neoverse N2",
        (0x41, 0xd4d) => "Cortex-A715",
        (0x41, 0xd4e) => "Cortex-X3",
        (0x41, 0xd4f) => "Neoverse V2",
        (0x61, 0x022) => "Icestorm (M1)",
        (0x61, 0x023) => "Firestorm (M1)",
        (0x61, 0x032) => "Blizzard (M2)",
        (0x61, 0x033) => "Avalanche (M2)",
        _ => return None,
    })
}

impl Linux {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        let root = root.into();
        let tables = |name: &str| {
            let files = ["usr/share/hwdata", "usr/share/misc", "var/lib/usbutils"];
            let files = files.map(|f| root.join(f).join(name));
            Ids::read(&files.each_ref().map(PathBuf::as_path))
        };
        let (pci, usb) = (tables("pci.ids"), tables("usb.ids"));
        Self { root, pci, usb }
    }

    fn bytes(&self, path: &str) -> Option<Vec<u8>> {
        std::fs::read(self.root.join(path)).ok()
    }

    fn read(&self, path: &str) -> Option<String> {
        let data = self.bytes(path)?;
        let text = String::from_utf8_lossy(&data).replace('\0', " ");
        let text = text.trim();
        (!text.is_empty()).then(|| text.to_owned())
    }

    fn number(&self, path: &str) -> Option<u64> {
        self.read(path)?.parse().ok()
    }

    fn hex(&self, path: &str) -> Option<u32> {
        hex(&self.read(path)?)
    }

    /// What is in a folder, as people would sort it
    fn list(&self, path: &str) -> Vec<String> {
        let entries = std::fs::read_dir(self.root.join(path));
        let names = entries.into_iter().flatten().flatten();
        let mut names: Vec<String> = names
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort_by(|a, b| compare_names(a, b));
        names
    }

    fn has(&self, path: &str) -> bool {
        self.root.join(path).exists()
    }

    /// The last name of where a link leads
    fn link(&self, path: &str) -> Option<String> {
        let target = std::fs::read_link(self.root.join(path)).ok()?;
        Some(target.file_name()?.to_string_lossy().into_owned())
    }

    /// What the firmware says about the computer
    fn dmi(&self, name: &str) -> Option<String> {
        let text = self.read(&format!("sys/class/dmi/id/{name}"))?;
        (!is_filler(&text)).then_some(text)
    }

    pub fn section(&self, section: &str, live: &Live) -> Vec<Group> {
        filled(match section {
            "overview" => self.overview(live),
            "processor" => self.processor(live),
            "memory" => self.memory(live),
            "graphics" => self.graphics(),
            "displays" => self.displays(),
            "storage" => self.storage(live),
            "network" => self.network(live),
            "bluetooth" => self.bluetooth(),
            "sound" => self.sound(),
            "usb" => self.usb(),
            "pci" => self.pci(),
            "input" => self.input(),
            "battery" => self.battery(),
            "sensors" => self.sensors(),
            "software" => vec![self.system()],
            _ => Vec::new(),
        })
    }

    // The computer

    fn kind(&self) -> &'static str {
        let maker = self.dmi("sys_vendor").unwrap_or_default().to_lowercase();
        let product = self.dmi("product_name").unwrap_or_default().to_lowercase();
        const VIRTUAL: [&str; 7] = [
            "qemu",
            "vmware",
            "innotek",
            "parallels",
            "xen",
            "bochs",
            "amazon ec2",
        ];
        let is_virtual = VIRTUAL.iter().any(|v| maker.contains(v))
            || product.contains("virtual machine")
            || product.contains("kvm");
        if is_virtual {
            return tr_later!("Virtual machine");
        }
        match self.number("sys/class/dmi/id/chassis_type") {
            Some(8..=10 | 14 | 31 | 32) => tr_later!("Laptop"),
            Some(11 | 30) => tr_later!("Tablet"),
            Some(13) => tr_later!("All in one"),
            Some(17 | 23 | 25 | 28 | 29) => tr_later!("Server"),
            Some(3..=7 | 15 | 16 | 24 | 35 | 36) => tr_later!("computer", "Desktop"),
            // Small boards have none.
            _ if self.has("proc/device-tree/model") => tr_later!("Single board"),
            _ => tr_later!("Computer"),
        }
    }

    fn model(&self) -> Option<String> {
        let maker = self.dmi("sys_vendor");
        // The product name of some is only a number, and what people know is the version.
        let product = self.dmi("product_name");
        let family = self.dmi("product_version");
        let product = match (&maker, product, family) {
            (Some(maker), Some(product), Some(family)) if maker == "LENOVO" => {
                Some(format!("{family} ({product})"))
            }
            (_, product, _) => product,
        };
        match (maker, product) {
            (Some(maker), Some(product)) if !product.starts_with(&maker) => {
                Some(format!("{maker} {product}"))
            }
            (_, Some(product)) => Some(product),
            (maker, None) => self.read("proc/device-tree/model").or(maker),
        }
    }

    fn processor_name(&self) -> Option<String> {
        let info = self.read("proc/cpuinfo")?;
        let named = line(&info, "model name").or_else(|| line(&info, "Model Name"));
        if let Some(name) = named {
            return Some(plain_name(name));
        }
        let mut cores: Vec<String> = Vec::new();
        let mut maker = 0;
        for (name, value) in info.lines().filter_map(|l| l.split_once(':')) {
            match name.trim() {
                "CPU implementer" => maker = hex(value).unwrap_or(0),
                "CPU part" => {
                    let known = hex(value).and_then(|part| arm_core(maker, part));
                    if let Some(known) = known.filter(|k| !cores.iter().any(|c| c == k)) {
                        cores.push(known.to_owned());
                    }
                }
                _ => {}
            }
        }
        match cores.is_empty() {
            true => line(&info, "Hardware")
                .or(line(&info, "cpu"))
                .map(str::to_owned),
            false => Some(formats::list(&cores)),
        }
    }

    fn threads(&self) -> usize {
        let online = self.read("sys/devices/system/cpu/online");
        online.map_or(0, |list| count_of(&list))
    }

    /// All of it, also what the firmware keeps for itself
    fn installed(&self, live: &Live) -> u64 {
        let modules: u64 = self.modules().iter().map(|m| m.size).sum();
        match modules {
            // Without them, it is a bit more than what programs can have.
            0 => live.memory.div_ceil(1 << 30) << 30,
            known => known,
        }
    }

    fn system_name(&self) -> Option<String> {
        let release = self
            .read("etc/os-release")
            .or_else(|| self.read("usr/lib/os-release"))?;
        line(&release, "PRETTY_NAME").map(str::to_owned)
    }

    fn overview(&self, live: &Live) -> Vec<Group> {
        let threads = self.threads();
        let processor = self.processor_name().map(|name| match threads {
            0 => name,
            count => format!("{name} × {count}"),
        });
        let graphics: Vec<String> = self.cards().iter().map(|c| self.card_name(c)).collect();
        let installed = self.installed(live);
        let kernel = self.read("proc/sys/kernel/osrelease");
        let bios = [
            self.dmi("bios_vendor"),
            self.dmi("bios_version"),
            self.dmi("bios_date"),
        ];
        let bios: Vec<_> = bios.into_iter().flatten().collect();
        let board = [
            self.dmi("board_vendor"),
            self.dmi("board_name"),
            self.dmi("board_version"),
        ];
        let board: Vec<_> = board.into_iter().flatten().collect();
        vec![
            Group::new(tr_later!("This computer"))
                // Translators: The model of a computer or a part, such as a product name
                .row(tr_later!("Model"), self.model())
                .kind(self.kind())
                .row(tr_later!("Processor"), processor)
                .row(
                    tr_later!("Memory"),
                    (installed > 0).then(|| memory(installed)),
                )
                // Translators: The graphics card of the computer
                .row(tr_later!("Graphics"), graphics.join(", "))
                .row(tr_later!("Motherboard"), board.join(" "))
                .row(tr_later!("Firmware"), bios.join(", "))
                .private(tr_later!("Serial number"), self.dmi("product_serial")),
            Group::new(tr_later!("System"))
                .private(tr_later!("Name"), self.read("proc/sys/kernel/hostname"))
                .row(tr_later!("Operating system"), self.system_name())
                .row(tr_later!("Kernel"), kernel.map(|k| format!("Linux {k}")))
                // Translators: How long the computer has been running since it was started
                .row(tr_later!("Uptime"), live.up()),
        ]
    }

    // Processor and memory

    fn processor(&self, live: &Live) -> Vec<Group> {
        let info = self.read("proc/cpuinfo").unwrap_or_default();
        let info_of = |name: &str| line(&info, name).map(str::to_owned);
        let folder = "sys/devices/system/cpu";
        let numbers = self.list(folder).into_iter();
        let numbers = numbers
            .filter_map(|n| n.strip_prefix("cpu")?.parse::<usize>().ok())
            .collect::<Vec<_>>();
        let of = |n: usize, name: &str| self.read(&format!("{folder}/cpu{n}/{name}"));
        let mut cores = BTreeSet::new();
        let mut packages = BTreeSet::new();
        for n in &numbers {
            let package = of(*n, "topology/physical_package_id");
            if let Some(core) = of(*n, "topology/core_id") {
                cores.insert((package.clone(), core));
            }
            packages.extend(package);
        }
        let known = |count: usize| (count > 0).then(|| count.to_string());
        let version = ["cpu family", "model", "stepping"].map(info_of);
        let version = match version {
            [Some(family), Some(model), Some(step)] => Some(tr!(
                "Family {family}, model {model}, stepping {step}",
                family,
                model,
                step
            )),
            _ => None,
        };
        let limit = |name: &str| {
            let all = numbers
                .iter()
                .filter_map(|n| of(*n, &format!("cpufreq/{name}"))?.parse::<u64>().ok());
            all.collect::<BTreeSet<_>>()
        };
        // There can be fast and slow cores.
        let speeds = |all: BTreeSet<u64>| {
            let all = all.iter().rev().map(|khz| hertz(khz * 1000));
            all.collect::<Vec<_>>().join(", ")
        };
        let flags = info_of("flags").or_else(|| info_of("Features"));
        let mut now = live.clone();
        let current = numbers
            .iter()
            .filter_map(|n| of(*n, "cpufreq/scaling_cur_freq")?.parse::<u64>().ok());
        let current: Vec<u64> = current.map(|khz| khz * 1000).collect();
        if !current.is_empty() {
            now.speeds = current;
        }
        vec![
            Group::new(tr_later!("Processor"))
                .row(tr_later!("Name"), self.processor_name())
                .row(tr_later!("Manufacturer"), info_of("vendor_id"))
                .row(tr_later!("Architecture"), std::env::consts::ARCH.to_owned())
                .row(tr_later!("Version"), version)
                .row(tr_later!("Microcode"), info_of("microcode"))
                .row(
                    tr_later!("Processors"),
                    known(packages.len()).filter(|_| packages.len() > 1),
                )
                .row(tr_later!("Cores"), known(cores.len()))
                // Translators: How many things a processor can do at once
                .row(tr_later!("Threads"), known(self.threads()))
                .row(
                    tr_later!("Maximum frequency"),
                    speeds(limit("cpuinfo_max_freq")),
                )
                .row(
                    tr_later!("Minimum frequency"),
                    speeds(limit("cpuinfo_min_freq")),
                )
                // Translators: What decides how fast the processor runs (Linux cpufreq)
                .row(tr_later!("Governor"), of(0, "cpufreq/scaling_governor")),
            now.activity(),
            self.caches(&numbers),
            now.each_core(),
            // Translators: What a processor can do
            Group::new(tr_later!("Features")).row(tr_later!("Supported"), flags),
        ]
    }

    fn caches(&self, numbers: &[usize]) -> Group {
        // Cores share some of them, so each is there several times.
        let mut all: BTreeSet<(String, String, String, String)> = BTreeSet::new();
        for n in numbers {
            let folder = format!("sys/devices/system/cpu/cpu{n}/cache");
            for index in self.list(&folder).iter().filter(|i| i.starts_with("index")) {
                let read = |name: &str| self.read(&format!("{folder}/{index}/{name}"));
                if let (Some(level), Some(kind), Some(size)) =
                    (read("level"), read("type"), read("size"))
                {
                    let shared = read("shared_cpu_list").unwrap_or_else(|| n.to_string());
                    all.insert((level, kind, size, shared));
                }
            }
        }
        let mut kinds: Vec<(String, Vec<(String, usize)>)> = Vec::new();
        for (level, kind, size, _) in all {
            let label = match &*kind {
                "Data" => tr!("L{level} data", level),
                "Instruction" => tr!("L{level} instruction", level),
                _ => format!("L{level}"),
            };
            if kinds.last().is_none_or(|(l, _)| *l != label) {
                kinds.push((label, Vec::new()));
            }
            let sizes = &mut kinds.last_mut().expect("it was added").1;
            match sizes.iter_mut().find(|(s, _)| *s == size) {
                Some((_, count)) => *count += 1,
                None => sizes.push((size, 1)),
            }
        }
        let size_of = |size: &str| {
            let kib = size.strip_suffix('K').and_then(|k| k.parse::<u64>().ok());
            kib.map_or(size.to_owned(), |k| memory(k * 1024))
        };
        kinds
            .iter()
            .fold(Group::new(tr_later!("Caches")), |group, (label, sizes)| {
                let sizes = sizes.iter().map(|(size, count)| match count {
                    1 => size_of(size),
                    _ => format!("{count} × {}", size_of(size)),
                });
                group.row(label.clone(), formats::list(&sizes.collect::<Vec<_>>()))
            })
    }

    fn modules(&self) -> Vec<Module> {
        // Only the administrator can read what the firmware says, but udev keeps it for everyone.
        let text = self.read("run/udev/data/+dmi:id").unwrap_or_default();
        let property = |name: &str| {
            let start = format!("E:{name}=");
            text.lines().find_map(|l| l.strip_prefix(&*start))
        };
        let get = |n: u64, name: &str| {
            let value = property(&format!("MEMORY_DEVICE_{n}_{name}"))?;
            (!is_filler(value)).then(|| value.to_owned())
        };
        let count = property("MEMORY_ARRAY_NUM_DEVICES").and_then(|c| c.parse().ok());
        let count: u64 = count.unwrap_or(0).min(256);
        let modules = (0..count).filter_map(|n| {
            Some(Module {
                size: get(n, "SIZE")?.parse::<u64>().ok().filter(|s| *s > 0)?,
                place: get(n, "LOCATOR"),
                kind: get(n, "TYPE"),
                form: get(n, "FORM_FACTOR"),
                speed: get(n, "CONFIGURED_SPEED_MTS").or_else(|| get(n, "SPEED_MTS")),
                maker: get(n, "MANUFACTURER"),
                part: get(n, "PART_NUMBER"),
                serial: get(n, "SERIAL_NUMBER"),
            })
        });
        modules.collect()
    }

    fn memory(&self, live: &Live) -> Vec<Group> {
        let info = self.read("proc/meminfo").unwrap_or_default();
        let amount = |name: &str| {
            let kib = line(&info, name)?.split(' ').next()?.parse::<u64>().ok()?;
            Some(memory(kib * 1024))
        };
        let installed = self.installed(live);
        let modules = self.modules();
        let first = modules.first();
        let kind = first.and_then(|m| Some([m.kind.clone()?, m.form.clone()?].join(" ")));
        let now = live
            .in_memory()
            .row(tr_later!("Cached files"), amount("Cached"))
            .row(tr_later!("Waiting to be written"), amount("Dirty"))
            // Translators: Memory that several programs use together
            .row(tr_later!("Shared"), amount("Shmem"));
        let mut groups = vec![
            Group::new(tr_later!("Memory"))
                .row(
                    tr_later!("memory", "Installed"),
                    (installed > 0).then(|| memory(installed)),
                )
                .row(tr_later!("Kind"), kind),
            now,
        ];
        for (i, module) in modules.into_iter().enumerate() {
            let place = module.place.unwrap_or_else(|| (i + 1).to_string());
            groups.push(
                Group::new(tr!("Module {place}", place))
                    .row(tr_later!("Size"), memory(module.size))
                    .row(tr_later!("Kind"), module.kind)
                    .row(
                        tr_later!("Speed"),
                        module.speed.map(|s| format!("{s} MT/s")),
                    )
                    .row(tr_later!("Manufacturer"), module.maker)
                    .row(tr_later!("Part number"), module.part)
                    .private(tr_later!("Serial number"), module.serial),
            );
        }
        groups
    }

    // Graphics and displays

    /// The folders of all graphics cards
    fn cards(&self) -> Vec<String> {
        let names = self.list("sys/class/drm").into_iter();
        let cards = names.filter(|n| {
            let number = n.strip_prefix("card").unwrap_or_default();
            !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit())
        });
        cards.map(|n| format!("sys/class/drm/{n}")).collect()
    }

    /// What `pci.ids` says about a device, and who has made it
    fn pci_names(&self, folder: &str) -> (Option<String>, Option<String>) {
        let id = |name: &str| self.hex(&format!("{folder}/{name}")).map(|n| n as u16);
        let Some(maker) = id("vendor") else {
            return (None, None);
        };
        let device = id("device").and_then(|d| self.pci.device(maker, d));
        (device, self.pci.maker(maker))
    }

    fn driver(&self, folder: &str) -> Option<String> {
        self.link(&format!("{folder}/driver"))
    }

    fn card_name(&self, card: &str) -> String {
        let folder = format!("{card}/device");
        match self.pci_names(&folder) {
            (Some(name), _) => marketing_name(&name),
            (None, Some(maker)) => maker,
            _ => self
                .driver(&folder)
                // Translators: The graphics card of the computer
                .unwrap_or_else(|| tr!("Graphics").into()),
        }
    }

    fn graphics(&self) -> Vec<Group> {
        let nvidia = self.read("proc/driver/nvidia/version");
        // The number is the first word with dots in it.
        let nvidia = nvidia.and_then(|text| {
            let mut words = text.split_whitespace();
            let is_number = |w: &&str| w.contains('.') && w.starts_with(|c: char| c.is_numeric());
            words.find(is_number).map(str::to_owned)
        });
        let mut groups: Vec<Group> = Vec::new();
        for card in self.cards() {
            let folder = format!("{card}/device");
            let read = |name: &str| self.read(&format!("{folder}/{name}"));
            let (name, maker) = self.pci_names(&folder);
            let driver = self.driver(&folder);
            let total = self.number(&format!("{folder}/mem_info_vram_total"));
            let used = self.number(&format!("{folder}/mem_info_vram_used"));
            let amounts = total.filter(|t| *t > 0).zip(used);
            let busy = read("gpu_busy_percent").and_then(|b| b.parse::<f64>().ok());
            let busy = busy.map(|b| b / 100.0);
            let ids = read("vendor").zip(read("device"));
            let ids = ids.map(|(maker, device)| format!("{maker}:{device}").replace("0x", ""));
            let number = nvidia
                .clone()
                .filter(|_| driver.as_deref() == Some("nvidia"));
            groups.push(
                Group::new(self.card_name(&card))
                    .row(tr_later!("Device"), name)
                    .row(tr_later!("Manufacturer"), maker)
                    // Translators: Software for hardware, not a person
                    .row(tr_later!("Driver"), driver)
                    .row(tr_later!("Driver version"), number)
                    // Translators: The share that is used, in percent
                    .bar(tr_later!("usage", "In use"), busy.map(percent), busy)
                    .bar(
                        tr_later!("Memory in use"),
                        amounts.map(|(all, used)| of(memory(used), memory(all))),
                        amounts.map(|(all, used)| used as f64 / all as f64),
                    )
                    // Translators: What connects the hardware in a computer
                    .row(tr_later!("Bus"), self.pci_link(&folder))
                    .row(tr_later!("ID"), ids),
            );
        }
        groups.push(self.vulkan());
        groups
    }

    /// Which drivers there are for Vulkan. They say so in files.
    fn vulkan(&self) -> Group {
        let mut group = Group::new(tr_later!("Vulkan"));
        for folder in ["usr/share/vulkan/icd.d", "etc/vulkan/icd.d"] {
            for name in self.list(folder) {
                let Some(text) = self.read(&format!("{folder}/{name}")) else {
                    continue;
                };
                let Ok(file) = serde_json::from_str::<serde_json::Value>(&text) else {
                    continue;
                };
                let version = file["ICD"]["api_version"].as_str().unwrap_or_default();
                let name = name.trim_end_matches(".json");
                // The architecture is at the end.
                let name = name.split('.').next().unwrap_or(name);
                let name = name.strip_suffix("_icd").unwrap_or(name);
                if group.value(name).is_none() {
                    group = group.row(name.to_owned(), format!("Vulkan {version}"));
                }
            }
        }
        group
    }

    fn displays(&self) -> Vec<Group> {
        let table = self
            .read("usr/share/hwdata/pnp.ids")
            .or_else(|| self.read("usr/share/misc/pnp.ids"));
        let table = table.unwrap_or_default();
        let maker_of = |letters: &str| {
            let mut lines = table.lines().filter_map(|l| l.split_once('\t'));
            let found = lines.find(|(id, _)| *id == letters);
            found.map_or(letters.to_owned(), |(_, name)| name.trim().to_owned())
        };
        let names = self.list("sys/class/drm").into_iter();
        let outputs = names.filter(|n| n.starts_with("card") && n.contains('-'));
        let displays = outputs.filter_map(|name| {
            let folder = format!("sys/class/drm/{name}");
            if self.read(&format!("{folder}/status")).as_deref() != Some("connected") {
                return None;
            }
            let output = name.split_once('-').map_or(&*name, |(_, output)| output);
            let edid = self.bytes(&format!("{folder}/edid"));
            let edid = edid.and_then(|e| Edid::read(&e)).unwrap_or_default();
            let modes = self.read(&format!("{folder}/modes")).unwrap_or_default();
            let mode = match edid.mode {
                Some((w, h, rate)) => Some(format!("{w} × {h}, {rate:.0} Hz")),
                None => modes.lines().next().map(|m| m.replace('x', " × ")),
            };
            let is_inside = ["eDP", "LVDS", "DSI"].iter().any(|k| output.starts_with(k));
            let title = match (&edid.name, is_inside) {
                (Some(name), _) => name.clone(),
                (None, true) => tr!("Built-in display").to_owned(),
                (None, false) => output.to_owned(),
            };
            let is_on = self.read(&format!("{folder}/enabled")).as_deref() == Some("enabled");
            let maker = (!edid.maker.is_empty()).then(|| maker_of(&edid.maker));
            let size = edid.diagonal().map(|inches| {
                let (width, height) = edid.size.unwrap_or_default();
                tr!(
                    "{size} inches ({width} × {height} cm)",
                    size = formats::fixed(inches, 1),
                    width,
                    height
                )
            });
            Some(
                Group::new(title)
                    .row(tr_later!("Manufacturer"), maker)
                    .row(tr_later!("Native resolution"), mode)
                    .row(tr_later!("Size"), size)
                    // Translators: When a display was made. A year follows
                    .row(tr_later!("Manufactured"), edid.year.map(|y| y.to_string()))
                    .row(tr_later!("Connected to"), output.to_owned())
                    .row(
                        tr_later!("Status"),
                        if is_on { tr!("On") } else { tr!("Off") }.to_owned(),
                    )
                    .private(tr_later!("Serial number"), edid.serial),
            )
        });
        displays.collect()
    }

    // Disks

    fn storage(&self, live: &Live) -> Vec<Group> {
        let mut groups = live.volumes(|disk| match &*disk.mount {
            "/" => trc!("disk", "System").to_owned(),
            "/home" => trc!("disk", "Home folders").to_owned(),
            "/boot" | "/boot/efi" | "/efi" => trc!("disk", "Boot").to_owned(),
            other => {
                let name = Path::new(other).file_name();
                name.map_or(other.to_owned(), |n| n.to_string_lossy().into_owned())
            }
        });
        for name in self.list("sys/block") {
            const MADE_UP: [&str; 6] = ["loop", "ram", "zram", "dm-", "md", "nbd"];
            if MADE_UP.iter().any(|m| name.starts_with(m)) {
                continue;
            }
            let folder = format!("sys/block/{name}");
            let read = |file: &str| self.read(&format!("{folder}/{file}"));
            let size = read("size").and_then(|s| s.parse::<u64>().ok());
            // An empty card reader or drive is there, too.
            let Some(size) = size.filter(|s| *s > 0).map(|s| s * 512) else {
                continue;
            };
            let is_removable = read("removable").as_deref() == Some("1");
            let spins = read("queue/rotational").as_deref() == Some("1");
            let kind = match name.get(..2).unwrap_or_default() {
                "nv" => tr!("SSD (NVMe)"),
                "mm" => tr!("Memory card"),
                "sr" => tr!("Optical drive"),
                "vd" | "xv" => tr!("Virtual disk"),
                // They often say that they spin.
                _ if is_removable => tr!("Removable disk"),
                _ if spins => tr!("Hard disk"),
                _ => tr!("SSD"),
            };
            let model = read("device/model").or_else(|| read("device/name"));
            let parts = self.list(&folder).into_iter();
            let parts = parts.filter(|p| self.has(&format!("{folder}/{p}/partition")));
            let parts = parts.filter_map(|part| {
                let size = self.number(&format!("{folder}/{part}/size"))?;
                Some((part, formats::bytes(size * 512)))
            });
            let group = Group::new(model.unwrap_or_else(|| name.clone()))
                .row(tr_later!("Kind"), kind.to_owned())
                .row(tr_later!("Size"), formats::bytes(size))
                .row(
                    tr_later!("Manufacturer"),
                    read("device/vendor").filter(|v| v != "ATA"),
                )
                .row(tr_later!("Device"), name.clone())
                .row(
                    tr_later!("Firmware"),
                    read("device/firmware_rev").or_else(|| read("device/rev")),
                )
                .private(tr_later!("Serial number"), read("device/serial"));
            groups.push(parts.fold(group, |group, (part, size)| {
                group.row(tr!("Partition {name}", name = part), size)
            }));
        }
        groups
    }

    // Networks and sound

    fn network(&self, live: &Live) -> Vec<Group> {
        let signals = self.read("proc/net/wireless").unwrap_or_default();
        let routes = self.read("proc/net/route").unwrap_or_default();
        let mut found: Vec<(u8, Group)> = Vec::new();
        for name in self.list("sys/class/net") {
            let folder = format!("sys/class/net/{name}");
            let read = |file: &str| self.read(&format!("{folder}/{file}"));
            let is_real = self.has(&format!("{folder}/device"));
            let is_up = matches!(read("operstate").as_deref(), Some("up" | "unknown"));
            // Containers have many of these.
            if name == "lo" || name.starts_with("veth") || (!is_real && !is_up) {
                continue;
            }
            let is_wireless = ["wireless", "phy80211"]
                .iter()
                .any(|f| self.has(&format!("{folder}/{f}")));
            let kind = match (is_wireless, is_real) {
                (true, _) => tr!("Wi-Fi"),
                (_, true) => tr!("Ethernet"),
                // Translators: A kind of network connection
                _ if self.has(&format!("{folder}/bridge")) => tr!("Bridge"),
                _ if self.has(&format!("{folder}/tun_flags")) => tr!("VPN or virtual machine"),
                _ if read("type").as_deref() == Some("65534") => tr!("VPN"),
                _ => trc!("network", "Virtual"),
            };
            let device = format!("{folder}/device");
            let (device_name, maker) = self.pci_names(&device);
            let traffic = live.networks.get(&name).cloned().unwrap_or_default();
            // It is -1 if there is no cable.
            let speed = read("speed").and_then(|s| s.parse::<u32>().ok());
            let speed = speed.filter(|s| *s > 0 && *s < 1 << 31);
            let speed = speed.map(|s| rate(f64::from(s)));
            let signal = signals.lines().find_map(|l| {
                let rest = l.trim().strip_prefix(&*name)?.strip_prefix(':')?;
                let level = rest.split_whitespace().nth(2)?.trim_end_matches('.');
                Some(format!("{level} dBm"))
            });
            let address = read("address").filter(|a| !a.trim_matches(['0', ':']).is_empty());
            let is_moving = traffic.received + traffic.sent > 0;
            let title = device_name.clone().map(|n| marketing_name(&n));
            let group = Group::new(format!("{kind} ({name})"))
                .row(
                    tr_later!("Status"),
                    if is_up {
                        tr!("Connected")
                    } else {
                        tr!("Not connected")
                    }
                    .to_owned(),
                )
                .private(tr_later!("Addresses"), traffic.addresses.join(", "))
                .private(tr_later!("Router"), gateway(&routes, &name))
                .row(tr_later!("Speed"), speed)
                // Translators: How strong the Wi-Fi signal is
                .row(tr_later!("Signal"), signal)
                .row(
                    trc_later!("bytes", "Received"),
                    is_moving.then(|| formats::bytes(traffic.received)),
                )
                .row(
                    trc_later!("bytes", "Sent"),
                    is_moving.then(|| formats::bytes(traffic.sent)),
                )
                .row(tr_later!("Device"), title)
                .row(tr_later!("Manufacturer"), maker)
                // Translators: Software for hardware, not a person
                .row(tr_later!("Driver"), self.driver(&device))
                .row(
                    tr_later!("MTU"),
                    read("mtu").and_then(|m| m.parse().ok()).map(mtu),
                )
                .private(tr_later!("MAC address"), address);
            found.push((u8::from(!is_up) + 2 * u8::from(!is_real), group));
        }
        found.sort_by_key(|(order, _)| *order);
        let resolv = self.read("etc/resolv.conf").unwrap_or_default();
        let servers = resolv.lines().filter_map(|l| l.strip_prefix("nameserver"));
        let servers: Vec<&str> = servers.map(str::trim).collect();
        let names =
            Group::new(tr_later!("DNS")).private(tr_later!("DNS servers"), servers.join(", "));
        found.into_iter().map(|(_, g)| g).chain([names]).collect()
    }

    fn bluetooth(&self) -> Vec<Group> {
        let names = self.list("sys/class/bluetooth").into_iter();
        // Those with a colon are connections.
        let names = names.filter(|n| !n.contains(':'));
        let adapters = names.map(|name| {
            let folder = format!("sys/class/bluetooth/{name}");
            // The device is a part of one on the bus, which has the names.
            let above = format!("{folder}/device/..");
            let read = |file: &str| self.read(&format!("{above}/{file}"));
            let ids = read("idVendor").zip(read("idProduct"));
            let known = ids.and_then(|(maker, device)| {
                let (maker, device) = (hex(&maker)? as u16, hex(&device)? as u16);
                Some((self.usb.maker(maker), self.usb.device(maker, device)))
            });
            let (maker, device) = known.unwrap_or_default();
            Group::new(tr!("Adapter {name}", name))
                .row(tr_later!("Device"), read("product").or(device))
                .row(tr_later!("Manufacturer"), read("manufacturer").or(maker))
                .row(
                    // Translators: Software for hardware, not a person
                    tr_later!("Driver"),
                    self.driver(&format!("{folder}/device")),
                )
                // Translators: A network interface, such as eth0
                .row(tr_later!("Interface"), name)
                .private(
                    tr_later!("MAC address"),
                    self.read(&format!("{folder}/address")),
                )
        });
        adapters.collect()
    }

    fn sound(&self) -> Vec<Group> {
        let text = self.read("proc/asound/cards").unwrap_or_default();
        // Each has two lines: ` 0 [PCH            ]: HDA-Intel - HDA Intel PCH`, and more about it.
        let cards = text.lines().filter_map(|l| {
            let (number, rest) = l.split_once('[')?;
            let (_, rest) = rest.split_once("]:")?;
            let (driver, name) = rest.split_once(" - ")?;
            let number: u32 = number.trim().parse().ok()?;
            Some((number, driver.trim().to_owned(), name.trim().to_owned()))
        });
        let cards = cards.map(|(number, driver, name)| {
            let folder = format!("proc/asound/card{number}");
            let parts = self.list(&folder);
            let codecs = parts.iter().filter(|p| p.starts_with("codec"));
            let codecs = codecs.filter_map(|codec| {
                let text = self.read(&format!("{folder}/{codec}"))?;
                line(&text, "Codec").map(str::to_owned)
            });
            let codecs: Vec<_> = codecs.collect();
            let device = format!("sys/class/sound/card{number}/device");
            let (device_name, maker) = self.pci_names(&device);
            Group::new(name)
                .row(tr_later!("Chips"), codecs.join(", "))
                .row(tr_later!("Device"), device_name)
                .row(tr_later!("Manufacturer"), maker)
                // Translators: Software for hardware, not a person
                .row(tr_later!("Driver"), self.driver(&device).unwrap_or(driver))
        });
        cards.collect()
    }

    // What is connected

    fn usb(&self) -> Vec<Group> {
        let folder = "sys/bus/usb/devices";
        let names = self.list(folder).into_iter();
        // Those with a colon are parts of a device, and `usb1` is a bus.
        let names = names.filter(|n| !n.contains(':') && !n.starts_with("usb"));
        let devices = names.map(|name| {
            let read = |file: &str| self.read(&format!("{folder}/{name}/{file}"));
            let id = |file: &str| Some(hex(&read(file)?)? as u16);
            let (maker, device) = (id("idVendor"), id("idProduct"));
            let known = maker.zip(device);
            let table = known.and_then(|(maker, device)| self.usb.device(maker, device));
            let maker_name = read("manufacturer").or_else(|| self.usb.maker(maker?));
            let class = id("bDeviceClass").unwrap_or(0) as u8;
            // For most, only their parts say what they are for.
            let class = match class {
                0 | 0xef | 0xff => {
                    let part = read(&format!("{name}:1.0/bInterfaceClass"));
                    part.and_then(|p| hex(&p)).map(|p| p as u8)
                }
                known => Some(known),
            };
            let title = read("product").or(table.clone());
            let speed = read("speed").and_then(|s| s.parse::<f64>().ok());
            let speed = speed.map(rate);
            Group::new(title.unwrap_or_else(|| tr!("Unknown device").to_owned()))
                .row(
                    tr_later!("Kind"),
                    class
                        .filter(|c| *c != 0xff)
                        .and_then(|c| self.usb.class(c, None)),
                )
                .row(tr_later!("Manufacturer"), maker_name)
                // Translators: The model of a computer or a part, such as a product name
                .row(tr_later!("Model"), table)
                .row(tr_later!("Speed"), speed)
                // Translators: Electrical power, such as in watts
                .row(tr_later!("Power"), read("bMaxPower").filter(|p| p != "0mA"))
                .row(tr_later!("USB version"), read("version"))
                .row(
                    tr_later!("ID"),
                    known.map(|(m, d)| format!("{m:04x}:{d:04x}")),
                )
                // Translators: Where a USB device is plugged in
                .row(tr_later!("Port"), name.clone())
                .private(tr_later!("Serial number"), read("serial"))
        });
        devices.collect()
    }

    /// How fast a device can talk to the rest
    fn pci_link(&self, folder: &str) -> Option<String> {
        let read = |file: &str| self.read(&format!("{folder}/{file}"));
        let width: u32 = read("current_link_width")?.parse().ok()?;
        let speed = read("current_link_speed").filter(|s| !s.starts_with("Unknown"))?;
        (width > 0 && width < 64).then(|| format!("{speed} × {width}"))
    }

    fn pci(&self) -> Vec<Group> {
        let folder = "sys/bus/pci/devices";
        let devices = self.list(folder).into_iter().map(|address| {
            let device = format!("{folder}/{address}");
            let id = |file: &str| Some(self.hex(&format!("{device}/{file}"))? as u16);
            let (name, maker) = self.pci_names(&device);
            let class = self.hex(&format!("{device}/class")).unwrap_or(0);
            let kind = self
                .pci
                .class((class >> 16) as u8, Some((class >> 8) as u8));
            let board = id("subsystem_vendor").and_then(|m| self.pci.maker(m));
            let number = id("vendor").zip(id("device"));
            let title = name.or_else(|| kind.clone());
            Group::new(title.unwrap_or_else(|| tr!("Unknown device").to_owned()))
                .row(tr_later!("Kind"), kind)
                .row(tr_later!("Manufacturer"), maker)
                .row(tr_later!("Card manufacturer"), board)
                // Translators: Software for hardware, not a person
                .row(tr_later!("Driver"), self.driver(&device))
                .row(tr_later!("connection", "Link"), self.pci_link(&device))
                .row(
                    tr_later!("ID"),
                    number.map(|(m, d)| format!("{m:04x}:{d:04x}")),
                )
                .row(tr_later!("Address"), address)
        });
        devices.collect()
    }

    fn input(&self) -> Vec<Group> {
        let text = self.read("proc/bus/input/devices").unwrap_or_default();
        let devices = text.split("\n\n").filter_map(|block| {
            let get = |start: &str| {
                let mut lines = block.lines();
                lines.find_map(|l| l.strip_prefix(start)).map(str::trim)
            };
            let name = get("N: Name=")?.trim_matches('"').to_owned();
            let handlers = get("H: Handlers=").unwrap_or_default();
            let has = |start: &str| handlers.split(' ').any(|h| h.starts_with(start));
            let lower = name.to_lowercase();
            let kind = if lower.contains("touchpad") || lower.contains("trackpad") {
                tr!("Trackpad")
            } else if lower.contains("touchscreen") {
                tr!("Touchscreen")
            } else if has("js") {
                tr!("Game controller")
            } else if has("mouse") {
                tr!("Mouse")
            } else if has("sysrq") || has("leds") {
                tr!("Keyboard")
            } else if has("kbd") {
                // Translators: An input device with a few buttons, such as the power button
                tr!("Buttons")
            } else {
                tr!("Other")
            };
            let ids = get("I:").unwrap_or_default();
            let id = |name: &str| {
                let mut words = ids.split(' ').filter_map(|w| w.split_once('='));
                words.find(|(n, _)| *n == name).map(|(_, v)| v)
            };
            let bus = id("Bus").and_then(hex).and_then(|bus| {
                Some(match bus {
                    0x03 => "USB",
                    0x05 => "Bluetooth",
                    // Translators: How a device is connected
                    0x11 => tr!("Built-in"),
                    0x18 => tr!("Built-in (I²C)"),
                    0x19 => tr!("Motherboard"),
                    0x1c => tr!("Built-in (SPI)"),
                    _ => return None,
                })
            });
            let number = id("Vendor").zip(id("Product"));
            let number = number.filter(|(maker, _)| *maker != "0000");
            Some(
                Group::new(name)
                    .row(tr_later!("Kind"), kind.to_owned())
                    .row(tr_later!("Connection"), bus.map(str::to_owned))
                    .row(tr_later!("ID"), number.map(|(m, d)| format!("{m}:{d}")))
                    .private(tr_later!("MAC address"), get("U: Uniq=").map(str::to_owned)),
            )
        });
        devices.collect()
    }

    // Power and warmth

    fn battery(&self) -> Vec<Group> {
        let folder = "sys/class/power_supply";
        let supplies = self.list(folder).into_iter().map(|name| {
            let read = |file: &str| self.read(&format!("{folder}/{name}/{file}"));
            let number = |file: &str| read(file)?.parse::<f64>().ok();
            if read("type").as_deref() != Some("Battery") {
                let is_on = read("online").map(|o| o != "0");
                let state = is_on.map(|o| {
                    if o {
                        tr!("Connected")
                    } else {
                        tr!("Not connected")
                    }
                });
                let group = Group::new(tr!("Power supply ({name})", name))
                    .row(tr_later!("Status"), state.map(str::to_owned));
                return (false, group);
            }
            // A mouse or so has its own.
            let is_of_device = read("scope").as_deref() == Some("Device");
            let level = number("capacity").map(|c| c / 100.0);
            let state = read("status").map(|s| match &*s {
                "Not charging" => tr!("Plugged in, not charging").to_owned(),
                "Charging" => tr!("Charging").to_owned(),
                "Discharging" => tr!("Discharging").to_owned(),
                "Full" => tr!("Full").to_owned(),
                "Unknown" => tr!("Unknown").to_owned(),
                _ => s,
            });
            // Some count energy, others charge.
            let pair = |a: &str, b: &str| number(a).zip(number(b)).filter(|(_, all)| *all > 0.0);
            let energy = pair("energy_full", "energy_full_design");
            let charge = pair("charge_full", "charge_full_design");
            let health = energy.or(charge).map(|(now, new)| now / new);
            let capacity = match (energy, charge) {
                (Some((now, new)), _) => Some(of(
                    formats::fixed(now / 1e6, 1),
                    format!("{} Wh", formats::fixed(new / 1e6, 1)),
                )),
                (_, Some((now, new))) => Some(of(
                    formats::fixed(now / 1e3, 0),
                    format!("{} mAh", formats::fixed(new / 1e3, 0)),
                )),
                _ => None,
            };
            let volts = number("voltage_now").map(|v| v / 1e6);
            let watts = number("power_now").map(|p| p.abs() / 1e6);
            let watts = watts.or_else(|| Some(number("current_now")?.abs() / 1e6 * volts?));
            let title = match is_of_device {
                true => read("model_name").unwrap_or_else(|| name.clone()),
                false => tr!("Battery ({name})", name),
            };
            let group = Group::new(title)
                // Translators: How full a battery is
                .bar(tr_later!("Level"), level.map(percent), level)
                .row(tr_later!("Status"), state)
                .bar(tr_later!("Health"), health.map(percent), health)
                .row(tr_later!("Full charge capacity"), capacity)
                .row(
                    tr_later!("Cycle count"),
                    read("cycle_count").filter(|c| c != "0" && c != "-1"),
                )
                .row(
                    // Translators: Electrical power, such as in watts
                    tr_later!("Power"),
                    watts
                        .filter(|w| *w > 0.05)
                        .map(|w| format!("{} W", formats::fixed(w, 1))),
                )
                .row(
                    tr_later!("Voltage"),
                    volts.map(|v| format!("{} V", formats::fixed(v, 2))),
                )
                .row(
                    // Translators: The chemistry of a battery, such as lithium-ion
                    tr_later!("Technology"),
                    read("technology").filter(|t| t != "Unknown"),
                )
                .row(tr_later!("Manufacturer"), read("manufacturer"))
                // Translators: The model of a computer or a part, such as a product name
                .row(tr_later!("Model"), read("model_name"))
                .private(
                    tr_later!("Serial number"),
                    read("serial_number").filter(|s| !is_filler(s)),
                );
            (!is_of_device, group)
        });
        // What the computer has comes before what is connected to it.
        let mut supplies: Vec<(bool, Group)> = supplies.collect();
        supplies.sort_by_key(|(is_own_battery, _)| !is_own_battery);
        let mut supplies: Vec<Group> = supplies.into_iter().map(|(_, g)| g).collect();
        // A computer that is always plugged in has nothing to say here.
        if !supplies.iter().any(|g| g.value("Level").is_some()) {
            supplies.clear();
        }
        supplies
    }

    fn sensors(&self) -> Vec<Group> {
        let mut groups = Vec::new();
        for chip in self.list("sys/class/hwmon") {
            let folder = format!("sys/class/hwmon/{chip}");
            let number = |file: &str| self.read(&format!("{folder}/{file}"))?.parse::<f64>().ok();
            let name = self.read(&format!("{folder}/name"));
            let mut group = Group::new(chip_name(&name.unwrap_or_else(|| chip.clone())));
            for file in self.list(&folder) {
                let Some((sensor, "input" | "average")) = file.split_once('_') else {
                    continue;
                };
                let at = sensor.find(|c: char| c.is_ascii_digit());
                let (kind, index) = sensor.split_at(at.unwrap_or(sensor.len()));
                let Some(value) = number(&file) else {
                    continue;
                };
                let (what, shown, share) = match kind {
                    "temp" => {
                        let most = ["crit", "max"]
                            .iter()
                            .find_map(|m| number(&format!("{sensor}_{m}")))
                            .filter(|m| (30_000.0..200_000.0).contains(m));
                        let name = tr!("Temperature {number}", number = index);
                        (name, celsius(value / 1e3), most.map(|m| value / m))
                    }
                    "fan" => {
                        // Translators: Revolutions per minute
                        let speed = tr!("{count} rpm", count = formats::fixed(value, 0));
                        (tr!("Fan {number}", number = index), speed, None)
                    }
                    "power" => (
                        tr!("Power {number}", number = index),
                        format!("{} W", formats::fixed(value / 1e6, 1)),
                        None,
                    ),
                    "in" => (
                        tr!("Voltage {number}", number = index),
                        format!("{} V", formats::fixed(value / 1e3, 2)),
                        None,
                    ),
                    "curr" => (
                        tr!("Current {number}", number = index),
                        format!("{} A", formats::fixed(value / 1e3, 2)),
                        None,
                    ),
                    _ => continue,
                };
                let label = self.read(&format!("{folder}/{sensor}_label"));
                group = group.bar(label.unwrap_or(what), shown, share);
            }
            groups.push(group);
        }
        // Small boards often only have these.
        if groups.iter().all(|g| g.rows.is_empty()) {
            let zones = self.list("sys/class/thermal").into_iter();
            let zones = zones.filter(|z| z.starts_with("thermal_zone"));
            groups.push(
                zones.fold(Group::new(tr_later!("Temperatures")), |group, zone| {
                    let folder = format!("sys/class/thermal/{zone}");
                    let value = self.read(&format!("{folder}/temp"));
                    let value = value.and_then(|v| v.parse::<f64>().ok());
                    let label = self.read(&format!("{folder}/type")).unwrap_or(zone);
                    group.row(label, value.map(|v| celsius(v / 1e3)))
                }),
            );
        }
        groups
    }

    fn system(&self) -> Group {
        let release = self.read("etc/os-release").unwrap_or_default();
        let get = |name: &str| line(&release, name).map(str::to_owned);
        let installed = self.list("var/lib/dpkg/info").into_iter();
        let installed = installed.filter(|f| f.ends_with(".list")).count();
        let installed = match installed {
            0 => {
                let entries = self.list("var/lib/pacman/local");
                entries.iter().filter(|e| e.contains('-')).count()
            }
            count => count,
        };
        Group::new(tr_later!("System"))
            .row(tr_later!("Operating system"), get("PRETTY_NAME"))
            .row(
                tr_later!("Version"),
                get("VERSION_ID").or_else(|| get("BUILD_ID")),
            )
            .row(tr_later!("Kernel"), self.read("proc/sys/kernel/osrelease"))
            .row(
                tr_later!("Kernel build"),
                self.read("proc/sys/kernel/version"),
            )
            .row(
                // Translators: How many software packages are installed
                tr_later!("Packages"),
                (installed > 0).then(|| formats::number(installed as f64, 0)),
            )
    }
}

struct Module {
    /// In bytes
    size: u64,
    place: Option<String>,
    kind: Option<String>,
    form: Option<String>,
    speed: Option<String>,
    maker: Option<String>,
    part: Option<String>,
    serial: Option<String>,
}

/// What people know a chip as is in brackets: `Navi 23 [Radeon RX 6600]`
fn marketing_name(name: &str) -> String {
    let inside = name.split_once('[').and_then(|(_, r)| r.split_once(']'));
    inside.map_or(name, |(inside, _)| inside).to_owned()
}

/// The router that an interface uses, which is in hex and backwards
fn gateway(routes: &str, interface: &str) -> Option<String> {
    routes.lines().find_map(|line| {
        let mut words = line.split_whitespace();
        let (name, target, router) = (words.next()?, words.next()?, words.next()?);
        if name != interface || target != "00000000" {
            return None;
        }
        let number = u32::from_str_radix(router, 16).ok().filter(|n| *n != 0)?;
        Some(std::net::Ipv4Addr::from(number.to_le_bytes()).to_string())
    })
}

/// What the chips that measure something are in
fn chip_name(name: &str) -> String {
    match name {
        "coretemp" | "k10temp" | "zenpower" | "cpu_thermal" => tr!("Processor ({name})", name),
        "amdgpu" | "nouveau" | "radeon" | "i915" | "xe" => tr!("Graphics ({name})", name),
        "nvme" | "drivetemp" => tr!("Disk ({name})", name),
        "acpitz" => tr!("Motherboard ({name})", name),
        "iwlwifi_1" | "mt7921_phy0" | "ath11k_hwmon" => tr!("Wi-Fi ({name})", name),
        "ACAD" | "AC" => tr!("Power supply ({name})", name),
        _ if name.starts_with("BAT") => tr!("Battery ({name})", name),
        _ => name.to_owned(),
    }
}

fn mtu(count: u64) -> String {
    trn!("{count} byte", "{count} bytes", count)
}
