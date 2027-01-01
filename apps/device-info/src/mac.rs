//! What macOS says: `system_profiler -json`, `sysctl` and a few other programs. Only their answers
//! are needed here, so this can be tried out anywhere.

use std::collections::HashMap;

use byo_kit::formats;
use byo_kit::{tr, tr_later, tr_now, trc, trc_later};
use serde_json::{Map, Value};

use crate::live::Live;
use crate::model::{Group, filled, hertz, memory, percent, rate};

/// What to ask `system_profiler` for, and which sections have something from that. What people
/// look at first is first.
pub const KINDS: [(&str, &[&str]); 14] = [
    (
        "SPHardwareDataType",
        &["overview", "processor", "memory", "software"],
    ),
    ("SPSoftwareDataType", &["overview", "software"]),
    ("SPDisplaysDataType", &["overview", "graphics", "displays"]),
    ("SPMemoryDataType", &["memory"]),
    ("SPStorageDataType", &["storage"]),
    ("SPNVMeDataType", &["storage"]),
    ("SPNetworkDataType", &["network"]),
    ("SPAirPortDataType", &["network"]),
    ("SPBluetoothDataType", &["bluetooth"]),
    ("SPAudioDataType", &["sound"]),
    ("SPUSBDataType", &["usb"]),
    // It has taken the place of the one before in newer systems.
    ("SPUSBHostDataType", &["usb"]),
    ("SPPCIDataType", &["pci"]),
    ("SPPowerDataType", &["battery"]),
];

#[derive(Default)]
pub struct Mac {
    /// Answers of `system_profiler`, by what they are about
    profile: HashMap<String, Vec<Value>>,
    sysctl: HashMap<String, String>,
    /// How full the battery is now
    power: String,
    /// Keyboards and so on
    input: Vec<Value>,
}

/// A text or number in an object
fn get(value: &Value, name: &str) -> Option<String> {
    match value.get(name)? {
        Value::String(text) => Some(text.trim().to_owned()).filter(|t| !t.is_empty()),
        Value::Number(number) => Some(number.to_string()),
        Value::Bool(is_so) => Some(if *is_so { tr!("Yes") } else { tr!("No") }.to_owned()),
        // Such as addresses
        Value::Array(all) => {
            let all: Vec<&str> = all.iter().filter_map(Value::as_str).collect();
            (!all.is_empty()).then(|| all.join(", "))
        }
        _ => None,
    }
}

fn items(value: &Value) -> &[Value] {
    value
        .get("_items")
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

fn name_of(value: &Value) -> Option<String> {
    get(value, "_name")
}

/// Many answers are names for programs, such as `spdisplays_yes`. This is what they mean.
fn plain(text: String) -> String {
    const STARTS: [&str; 10] = [
        "spairport_security_mode_",
        "sppci_vendor_",
        "spdisplays_vendor_",
        "spdisplays_",
        "sppci_",
        "spusb_",
        "spaudio_",
        "coreaudio_device_type_",
        "spairport_",
        "attrib_",
    ];
    let start = STARTS.iter().find_map(|s| text.strip_prefix(*s));
    let Some(rest) = start else {
        return match &*text {
            "TRUE" => tr!("Yes").to_owned(),
            "FALSE" => tr!("No").to_owned(),
            _ => text,
        };
    };
    if let Some(version) = rest.strip_prefix("metal") {
        let version = version.trim_start_matches("featureset").trim_matches('_');
        return format!("Metal {version}").trim_end().to_owned();
    }
    match rest {
        // Translators: How a device is connected
        "builtin" => tr!("Built-in").to_owned(),
        "usb" | "hdmi" | "pci" => rest.to_uppercase(),
        "displayport" => "DisplayPort".to_owned(),
        "yes" => tr!("Yes").to_owned(),
        "no" => tr!("No").to_owned(),
        "on" => tr!("On").to_owned(),
        "off" => tr!("Off").to_owned(),
        "bluetooth" | "airplay" | "virtual" | "aggregate" => capital(rest),
        // The rest is close enough to words.
        _ => capital(&rest.replace(['_', '-'], " ")),
    }
}

fn capital(text: &str) -> String {
    let mut chars = text.chars();
    let first = chars.next().map(|c| c.to_uppercase().to_string());
    first.unwrap_or_default() + chars.as_str()
}

fn is_yes(value: &Value, name: &str) -> bool {
    if let Some(Value::Bool(is_so)) = value.get(name) {
        return *is_so;
    }
    let text = get(value, name).unwrap_or_default().to_lowercase();
    text == "true" || text.ends_with("yes")
}

/// `3024 x 1964` as others write it
fn times(text: String) -> String {
    text.replace(" x ", " × ")
}

impl Mac {
    /// An answer of `system_profiler -json`
    pub fn learn(&mut self, json: &str) {
        match serde_json::from_str::<Map<String, Value>>(json) {
            Ok(answer) => {
                let lists = answer.into_iter().filter_map(|(kind, list)| match list {
                    Value::Array(list) => Some((kind, list)),
                    _ => None,
                });
                self.profile.extend(lists);
            }
            Err(e) => tracing::warn!("can't read what system_profiler says: {e}"),
        }
    }

    /// An answer of `sysctl hw machdep.cpu kern`
    pub fn learn_sysctl(&mut self, text: &str) {
        let lines = text.lines().filter_map(|l| l.split_once(": "));
        let lines = lines.map(|(name, value)| (name.to_owned(), value.trim().to_owned()));
        self.sysctl.extend(lines);
    }

    /// An answer of `pmset -g batt`
    pub fn learn_power(&mut self, text: String) {
        self.power = text;
    }

    /// An answer of `hidutil list --ndjson`, with one device in each line
    pub fn learn_input(&mut self, text: &str) {
        let lines = text.lines().filter_map(|l| serde_json::from_str(l).ok());
        self.input = lines.collect();
    }

    fn all(&self, kind: &str) -> &[Value] {
        self.profile.get(kind).map_or(&[], Vec::as_slice)
    }

    fn sysctl(&self, name: &str) -> Option<String> {
        self.sysctl.get(name).filter(|v| !v.is_empty()).cloned()
    }

    fn amount(&self, name: &str) -> Option<u64> {
        self.sysctl(name)?.parse().ok().filter(|n| *n > 0)
    }

    /// The only one of a kind
    fn one(&self, kind: &str, name: &str) -> Option<String> {
        get(self.all(kind).first()?, name)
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
            "sensors" => vec![live.warmth()],
            "software" => vec![self.system()],
            _ => Vec::new(),
        })
    }

    fn chip(&self) -> Option<String> {
        let hardware = |name| self.one("SPHardwareDataType", name);
        hardware("chip_type")
            .or_else(|| self.sysctl("machdep.cpu.brand_string"))
            .or_else(|| hardware("cpu_type"))
    }

    fn installed(&self) -> Option<String> {
        let known = self.amount("hw.memsize").map(memory);
        known.or_else(|| self.one("SPHardwareDataType", "physical_memory"))
    }

    fn overview(&self, live: &Live) -> Vec<Group> {
        let hardware = |name| self.one("SPHardwareDataType", name);
        let software = |name| self.one("SPSoftwareDataType", name);
        let name = hardware("machine_name");
        let lower = name.clone().unwrap_or_default().to_lowercase();
        let kind = match &*lower {
            n if n.contains("book") => tr_later!("Laptop"),
            n if n.contains("imac") => tr_later!("All in one"),
            n if n.contains("virtual") => tr_later!("Virtual machine"),
            _ => tr_later!("computer", "Desktop"),
        };
        let cores = self.sysctl("hw.physicalcpu");
        let processor = self.chip().map(|chip| match cores {
            Some(cores) => format!("{chip} × {cores}"),
            None => chip,
        });
        let cards = self.all("SPDisplaysDataType").iter();
        let cards: Vec<String> = cards.filter_map(card_name).collect();
        vec![
            Group::new(tr_later!("This computer"))
                // Translators: The model of a computer or a part, such as a product name
                .row(tr_later!("Model"), name.or_else(|| self.sysctl("hw.model")))
                .kind(kind)
                .row(
                    tr_later!("Model identifier"),
                    hardware("machine_model").or_else(|| self.sysctl("hw.model")),
                )
                .row(tr_later!("Processor"), processor)
                .row(tr_later!("Memory"), self.installed())
                // Translators: The graphics card of the computer
                .row(tr_later!("Graphics"), cards.join(", "))
                .row(tr_later!("Firmware"), hardware("boot_rom_version"))
                .private(tr_later!("Model number"), hardware("model_number"))
                .private(tr_later!("Serial number"), hardware("serial_number"))
                .private(tr_later!("Hardware UUID"), hardware("platform_UUID")),
            Group::new(tr_later!("System"))
                .private(
                    tr_later!("Name"),
                    software("local_host_name").unwrap_or_else(|| live.host.clone()),
                )
                .row(tr_later!("Operating system"), self.system_name())
                .row(tr_later!("Kernel"), software("kernel_version"))
                // Translators: How long the computer has been running since it was started
                .row(tr_later!("Uptime"), live.up()),
        ]
    }

    fn system_name(&self) -> Option<String> {
        let known = self.one("SPSoftwareDataType", "os_version");
        known.or_else(|| Some(format!("macOS {}", self.sysctl("kern.osproductversion")?)))
    }

    /// Kinds of cores, such as fast and slow ones: what they are called, and where they are in `sysctl`
    fn levels(&self) -> Vec<(String, String)> {
        let count = self.amount("hw.nperflevels").unwrap_or(0).min(8);
        let levels = (0..count).map(|i| {
            let at = format!("hw.perflevel{i}");
            let name = self.sysctl(&format!("{at}.name"));
            let name = name.map(|name| match &*name {
                // Translators: Fast cores of a processor
                "Performance" => trc!("cores", "Performance").to_owned(),
                // Translators: Cores of a processor that need less power
                "Efficiency" => trc!("cores", "Efficiency").to_owned(),
                _ => name,
            });
            (
                name.unwrap_or_else(|| tr!("Level {number}", number = i)),
                at,
            )
        });
        levels.collect()
    }

    fn processor(&self, live: &Live) -> Vec<Group> {
        let count = |name: &str| self.sysctl(name).filter(|c| c != "0");
        let levels = self.levels();
        let mut main = Group::new(tr_later!("Processor"))
            .row(tr_later!("Name"), self.chip())
            .row(tr_later!("Architecture"), std::env::consts::ARCH.to_owned())
            .row(tr_later!("Cores"), count("hw.physicalcpu"))
            // Translators: How many things a processor can do at once
            .row(tr_later!("Threads"), count("hw.logicalcpu"))
            .row(
                // Translators: How fast the processor runs
                tr_later!("Frequency"),
                self.amount("hw.cpufrequency").map(hertz),
            );
        for (name, at) in &levels {
            // Translators: {name} is Performance or Efficiency, for example.
            let label = tr!("{name} cores", name);
            main = main.row(label, count(&format!("{at}.physicalcpu")));
        }
        const CACHES: [(&str, &str); 4] = [
            ("l1icachesize", tr_later!("L1 instruction")),
            ("l1dcachesize", tr_later!("L1 data")),
            ("l2cachesize", "L2"),
            ("l3cachesize", "L3"),
        ];
        let mut caches = Group::new(tr_later!("Caches"));
        for (key, label) in CACHES {
            if levels.is_empty() {
                let size = self.amount(&format!("hw.{key}"));
                caches = caches.row(label, size.map(memory));
            }
            for (name, at) in &levels {
                let size = self.amount(&format!("{at}.{key}"));
                caches = caches.row(format!("{}, {name}", tr_now!(label)), size.map(memory));
            }
        }
        let start = "hw.optional.arm.FEAT_";
        let features = self.sysctl.iter().filter(|(_, value)| *value == "1");
        let features = features.filter_map(|(name, _)| name.strip_prefix(start));
        let mut features: Vec<&str> = features.collect();
        features.sort_unstable();
        let features = match features.is_empty() {
            true => self.sysctl("machdep.cpu.features"),
            false => Some(features.join(" ")),
        };
        vec![
            main,
            live.activity(),
            caches,
            live.each_core(),
            // Translators: What a processor can do
            Group::new(tr_later!("Features")).row(tr_later!("Supported"), features),
        ]
    }

    fn memory(&self, live: &Live) -> Vec<Group> {
        let kinds = self.all("SPMemoryDataType");
        let first = kinds.first().unwrap_or(&Value::Null);
        let mut groups = vec![
            Group::new(tr_later!("Memory"))
                .row(tr_later!("memory", "Installed"), self.installed())
                .row(tr_later!("Kind"), get(first, "dimm_type"))
                .row(tr_later!("Manufacturer"), get(first, "dimm_manufacturer")),
            live.in_memory(),
        ];
        // Only those with a processor from Intel have modules.
        for module in kinds.iter().flat_map(items) {
            // Translators: A memory module
            let name = name_of(module).unwrap_or_else(|| tr!("Module").into());
            groups.push(
                Group::new(name)
                    .row(tr_later!("Size"), get(module, "dimm_size"))
                    .row(tr_later!("Kind"), get(module, "dimm_type"))
                    .row(tr_later!("Speed"), get(module, "dimm_speed"))
                    .row(tr_later!("Manufacturer"), get(module, "dimm_manufacturer"))
                    .row(tr_later!("Part number"), get(module, "dimm_part_number"))
                    .private(
                        tr_later!("Serial number"),
                        get(module, "dimm_serial_number"),
                    ),
            );
        }
        groups
    }

    fn graphics(&self) -> Vec<Group> {
        let cards = self.all("SPDisplaysDataType").iter().map(|card| {
            let get = |name: &str| get(card, name).map(plain);
            let metal = get("spdisplays_mtlgpufamilysupport").or_else(|| get("spdisplays_metal"));
            let memory = get("spdisplays_vram").or_else(|| get("spdisplays_vram_shared"));
            // Translators: The graphics card of the computer
            Group::new(card_name(card).unwrap_or_else(|| tr!("Graphics").into()))
                .row(tr_later!("Manufacturer"), get("spdisplays_vendor"))
                .row(tr_later!("Cores"), get("sppci_cores"))
                // Translators: Apple’s software for graphics. Don’t translate it
                .row(tr_later!("Metal"), metal)
                .row(tr_later!("Memory"), memory)
                .row(tr_later!("Connection"), get("sppci_bus"))
        });
        cards.collect()
    }

    fn displays(&self) -> Vec<Group> {
        let cards = self.all("SPDisplaysDataType").iter();
        let displays = cards.flat_map(|card| {
            let displays = card.get("spdisplays_ndrvs").and_then(Value::as_array);
            displays.into_iter().flatten()
        });
        let displays = displays.map(|display| {
            let get = |name: &str| get(display, name).map(plain);
            let resolution = get("_spdisplays_resolution").or_else(|| get("spdisplays_resolution"));
            let state = match (
                is_yes(display, "spdisplays_main"),
                is_yes(display, "spdisplays_online"),
            ) {
                (true, _) => tr!("On, main display"),
                (_, true) => tr!("On"),
                _ => tr!("Off"),
            };
            let year = get("_spdisplays_display-year").filter(|y| y != "0");
            let serial = get("spdisplays_display-serial-number")
                .or_else(|| get("_spdisplays_display-serial-number"));
            Group::new(name_of(display).unwrap_or_else(|| tr!("Display").into()))
                .row(tr_later!("Kind"), get("spdisplays_display_type"))
                .row(
                    tr_later!("Resolution"),
                    get("_spdisplays_pixels").map(times),
                )
                .row(tr_later!("Scaled to"), resolution.map(times))
                .row(tr_later!("Connection"), get("spdisplays_connection_type"))
                .row(tr_later!("Status"), state.to_owned())
                // Translators: When a battery or display was made. A year follows
                .row(tr_later!("Manufactured"), year)
                .private(tr_later!("Serial number"), serial.filter(|s| s != "0"))
        });
        displays.collect()
    }

    fn storage(&self, live: &Live) -> Vec<Group> {
        let known = self.all("SPStorageDataType");
        let name = |disk: &crate::live::Disk| {
            let mut all = known.iter();
            let volume = all.find(|v| get(v, "mount_point").as_ref() == Some(&disk.mount));
            let name = volume.and_then(name_of);
            name.unwrap_or_else(|| disk.name.clone())
        };
        let mut groups = live.volumes(name);
        let disks = self.all("SPNVMeDataType").iter().flat_map(items);
        let disks = disks.map(|disk| {
            let size = disk.get("size_in_bytes").and_then(Value::as_u64);
            let size = size.map(formats::bytes).or_else(|| get(disk, "size"));
            let name = get(disk, "device_model").or_else(|| name_of(disk));
            Group::new(name.unwrap_or_else(|| tr!("Disk").into()))
                .row(tr_later!("Kind"), tr!("SSD (NVMe)").to_owned())
                .row(tr_later!("Size"), size)
                // Translators: Whether a disk works as it should
                .row(tr_later!("Health"), get(disk, "smart_status"))
                .row(tr_later!("Device"), get(disk, "bsd_name"))
                .row(tr_later!("Firmware"), get(disk, "device_revision"))
                .private(tr_later!("Serial number"), get(disk, "device_serial"))
        });
        groups.extend(disks);
        // Others are only known by what is on them.
        for drive in known.iter().filter_map(|v| v.get("physical_drive")) {
            let Some(name) = get(drive, "device_name") else {
                continue;
            };
            if groups.iter().any(|g| g.title == name) {
                continue;
            }
            let kind = get(drive, "medium_type").map(|kind| match &*kind {
                "ssd" => tr!("SSD").to_owned(),
                "rotational" => tr!("Hard disk").to_owned(),
                other => capital(other),
            });
            let place = match is_yes(drive, "is_internal_disk") {
                true => trc!("disk", "Internal"),
                false => trc!("disk", "External"),
            };
            groups.push(
                Group::new(name)
                    .row(tr_later!("Kind"), kind)
                    .row(tr_later!("Location"), place.to_owned())
                    .row(tr_later!("Connection"), get(drive, "protocol"))
                    // Translators: Whether a disk works as it should
                    .row(tr_later!("Health"), get(drive, "smart_status")),
            );
        }
        groups
    }

    fn network(&self, live: &Live) -> Vec<Group> {
        let radios = self.all("SPAirPortDataType").iter().flat_map(|a| {
            let list = a.get("spairport_airport_interfaces");
            list.and_then(Value::as_array).into_iter().flatten()
        });
        let radios: Vec<&Value> = radios.collect();
        let mut groups: Vec<(bool, Group)> = Vec::new();
        for service in self.all("SPNetworkDataType") {
            let interface = get(service, "interface").unwrap_or_default();
            let traffic = live.networks.get(&interface).cloned().unwrap_or_default();
            let radio = radios
                .iter()
                .find(|r| name_of(r).as_ref() == Some(&interface));
            let current = radio.and_then(|r| r.get("spairport_current_network_information"));
            let on_air = |name: &str| get(current?, name).map(plain);
            let inside = |part: &str, name: &str| get(service.get(part)?, name);
            let addresses = match traffic.addresses.is_empty() {
                true => get(service, "ip_address"),
                false => Some(traffic.addresses.join(", ")),
            };
            let is_connected = get(service, "ip_address").is_some();
            let state = if is_connected {
                tr!("Connected")
            } else {
                tr!("Not connected")
            };
            let is_moving = traffic.received + traffic.sent > 0;
            let title = name_of(service).unwrap_or_else(|| tr!("Network").into());
            let group = Group::new(format!("{title} ({interface})"))
                .row(tr_later!("Status"), state.to_owned())
                .private(tr_later!("Addresses"), addresses)
                .private(tr_later!("Router"), inside("IPv4", "Router"))
                .private(tr_later!("DNS servers"), inside("DNS", "ServerAddresses"))
                .row(tr_later!("Kind"), on_air("spairport_network_phymode"))
                // Translators: The channel of a Wi-Fi network
                .row(tr_later!("Channel"), on_air("spairport_network_channel"))
                .row(
                    tr_later!("Signal and noise"),
                    on_air("spairport_signal_noise"),
                )
                .row(
                    tr_later!("Speed"),
                    on_air("spairport_network_rate").map(|r| format!("{r} Mbit/s")),
                )
                .row(
                    tr_later!("Security"),
                    on_air("spairport_security_mode").map(|s| s.replace("Wpa", "WPA")),
                )
                .row(
                    trc_later!("bytes", "Received"),
                    is_moving.then(|| formats::bytes(traffic.received)),
                )
                .row(
                    trc_later!("bytes", "Sent"),
                    is_moving.then(|| formats::bytes(traffic.sent)),
                )
                .private(
                    tr_later!("MAC address"),
                    inside("Ethernet", "MAC Address").or(traffic.hardware),
                );
            groups.push((!is_connected, group));
        }
        // Those that are used come first, and stay in their order otherwise.
        groups.sort_by_key(|(is_last, _)| *is_last);
        groups.into_iter().map(|(_, g)| g).collect()
    }

    fn bluetooth(&self) -> Vec<Group> {
        let mut groups = Vec::new();
        for answer in self.all("SPBluetoothDataType") {
            let adapter = answer.get("controller_properties").unwrap_or(&Value::Null);
            let get_plain = |name: &str| get(adapter, name).map(plain);
            groups.push(
                // Translators: The Bluetooth hardware of the computer
                Group::new(tr_later!("Adapter"))
                    .row(tr_later!("Status"), get_plain("controller_state"))
                    .row(tr_later!("Chip"), get_plain("controller_chipset"))
                    .row(
                        tr_later!("Firmware"),
                        get_plain("controller_firmwareVersion"),
                    )
                    .row(tr_later!("Connection"), get_plain("controller_transport"))
                    .private(tr_later!("MAC address"), get(adapter, "controller_address")),
            );
            for (list, state) in [
                ("device_connected", tr!("Connected")),
                ("device_not_connected", tr!("Not connected")),
            ] {
                let devices = answer.get(list).and_then(Value::as_array);
                // Each is an object with only one entry, which has the name.
                let devices = devices.into_iter().flatten().filter_map(Value::as_object);
                for (name, device) in devices.flatten() {
                    let level = |name: &str| get(device, name);
                    let charge = [
                        level("device_batteryLevelMain"),
                        level("device_batteryLevelLeft")
                            .map(|p| tr!("left {percent}", percent = p)),
                        level("device_batteryLevelRight")
                            .map(|p| tr!("right {percent}", percent = p)),
                        level("device_batteryLevelCase")
                            .map(|p| tr!("case {percent}", percent = p)),
                    ];
                    let charge: Vec<String> = charge.into_iter().flatten().collect();
                    groups.push(
                        Group::new(name.clone())
                            .row(tr_later!("Status"), state.to_owned())
                            .row(tr_later!("Kind"), get(device, "device_minorType"))
                            .row(tr_later!("Battery"), capital(&charge.join(", ")))
                            .row(tr_later!("Firmware"), get(device, "device_firmwareVersion"))
                            .private(tr_later!("MAC address"), get(device, "device_address")),
                    );
                }
            }
        }
        groups
    }

    fn sound(&self) -> Vec<Group> {
        let devices = self.all("SPAudioDataType").iter().flat_map(items);
        let devices = devices.map(|device| {
            let get = |name: &str| get(device, name).map(plain);
            let is = |name: &str| is_yes(device, name);
            let used = match (
                is("coreaudio_default_audio_output_device"),
                is("coreaudio_default_audio_input_device"),
            ) {
                (true, true) => tr!("Output and input"),
                // Translators: For sound, such as loudspeakers
                (true, false) => tr!("Output"),
                // Translators: For sound, such as a microphone
                (false, true) => tr!("Input"),
                _ => "",
            };
            let rate = get("coreaudio_device_srate").and_then(|r| r.parse::<f64>().ok());
            Group::new(name_of(device).unwrap_or_else(|| tr!("Sound").into()))
                .row(tr_later!("Default for"), used.to_owned())
                .row(
                    tr_later!("Manufacturer"),
                    get("coreaudio_device_manufacturer"),
                )
                .row(tr_later!("Connection"), get("coreaudio_device_transport"))
                .row(tr_later!("Output channels"), get("coreaudio_device_output"))
                .row(tr_later!("Input channels"), get("coreaudio_device_input"))
                .row(
                    tr_later!("Sample rate"),
                    rate.map(|r| format!("{} kHz", formats::number(r / 1000.0, 1))),
                )
        });
        devices.collect()
    }

    fn usb(&self) -> Vec<Group> {
        /// Devices, and those that are connected to them
        fn walk(value: &Value, groups: &mut Vec<Group>) {
            for device in items(value) {
                let either = |old: &str, new: &str| get(device, old).or_else(|| get(device, new));
                let maker = either("manufacturer", "USBDeviceKeyVendorName");
                // `0x046d  (Logitech Inc.)`
                let vendor = either("vendor_id", "USBDeviceKeyVendorID").map(|v| {
                    let number = v.split(' ').next().unwrap_or_default();
                    match number {
                        "apple_vendor_id" => "0x05ac".to_owned(),
                        _ => number.to_owned(),
                    }
                });
                let product = either("product_id", "USBDeviceKeyProductID");
                let number = vendor.zip(product);
                let number = number.map(|(m, d)| format!("{m}:{d}").replace("0x", ""));
                let group =
                    Group::new(name_of(device).unwrap_or_else(|| tr!("Unknown device").into()))
                        .row(tr_later!("Manufacturer"), maker)
                        .row(
                            tr_later!("Speed"),
                            either("device_speed", "USBDeviceKeyLinkSpeed").map(speed),
                        )
                        .row(tr_later!("Version"), get(device, "bcd_device"))
                        .row(tr_later!("ID"), number)
                        .private(
                            tr_later!("Serial number"),
                            either("serial_num", "USBDeviceKeySerialNumber"),
                        );
                if !group.rows.is_empty() {
                    groups.push(group);
                }
                walk(device, groups);
            }
        }
        let mut groups = Vec::new();
        for kind in ["SPUSBDataType", "SPUSBHostDataType"] {
            // Both can be there, with the same devices.
            if groups.is_empty() {
                self.all(kind).iter().for_each(|bus| walk(bus, &mut groups));
            }
        }
        groups
    }

    fn pci(&self) -> Vec<Group> {
        let devices = self.all("SPPCIDataType").iter().map(|device| {
            let get = |name: &str| get(device, name).map(plain);
            Group::new(name_of(device).unwrap_or_else(|| tr!("Unknown device").into()))
                .row(tr_later!("Kind"), get("sppci_device_type"))
                // Translators: Where a card is plugged in
                .row(tr_later!("Slot"), get("sppci_slot_name"))
                // Translators: Software for hardware, not a person
                .row(tr_later!("Driver"), get("sppci_driver_installed"))
                .row(tr_later!("Link speed"), get("sppci_link-speed"))
                .row(tr_later!("Link width"), get("sppci_link-width"))
                .row(tr_later!("Manufacturer"), get("sppci_vendor-id"))
                .row(tr_later!("ID"), get("sppci_device-id"))
        });
        devices.collect()
    }

    fn input(&self) -> Vec<Group> {
        let mut groups: Vec<Group> = Vec::new();
        for device in &self.input {
            let number = |names: [&str; 2]| {
                let mut found = names.iter().filter_map(|n| device.get(n)?.as_u64());
                found.next()
            };
            // Only what people use. There are many more for sensors and the like.
            let page = number(["PrimaryUsagePage", "UsagePage"]);
            let kind = match (page, number(["PrimaryUsage", "Usage"])) {
                (Some(1), Some(1 | 2)) => tr!("Mouse or trackpad"),
                (Some(1), Some(4 | 5)) => tr!("Game controller"),
                (Some(1), Some(6 | 7)) => tr!("Keyboard"),
                (Some(13), _) => tr!("Touch or pen"),
                _ => continue,
            };
            let Some(name) = get(device, "Product") else {
                continue;
            };
            // One device can be several things.
            if let Some(known) = groups.iter_mut().find(|g| g.title == name) {
                let kinds = &mut known.rows[0].value;
                if !kinds.contains(kind) {
                    *kinds = format!("{kinds}, {kind}");
                }
                continue;
            }
            let group = Group::new(name)
                .row(tr_later!("Kind"), kind.to_owned())
                .row(tr_later!("Connection"), get(device, "Transport"))
                .row(tr_later!("Manufacturer"), get(device, "Manufacturer"))
                .private(tr_later!("Serial number"), get(device, "SerialNumber"));
            groups.push(group);
        }
        groups
    }

    fn battery(&self) -> Vec<Group> {
        let all = self.all("SPPowerDataType");
        let part = |name: &str| all.iter().find_map(|v| v.get(name));
        let Some(health) = part("sppower_battery_health_info") else {
            return Vec::new();
        };
        let charge = part("sppower_battery_charge_info").unwrap_or(&Value::Null);
        let model = part("sppower_battery_model_info").unwrap_or(&Value::Null);
        let now = power_now(&self.power);
        let level = match &now {
            Some((level, _)) => Some(*level),
            None => get(charge, "sppower_battery_state_of_charge").and_then(|c| c.parse().ok()),
        };
        let state = match &now {
            Some((_, state)) => state.clone(),
            None if is_yes(charge, "sppower_battery_fully_charged") => tr!("Full").to_owned(),
            None if is_yes(charge, "sppower_battery_is_charging") => tr!("Charging").to_owned(),
            None => String::new(),
        };
        let left = get(health, "sppower_battery_health_maximum_capacity");
        let share = left.as_ref().and_then(|c| {
            let health: f64 = c.trim_end_matches('%').trim().parse().ok()?;
            Some(health / 100.0)
        });
        let charger = all.iter().find(|v| {
            let name = name_of(v).unwrap_or_default();
            name.contains("charger")
        });
        let charger = charger.unwrap_or(&Value::Null);
        let is_plugged = is_yes(charger, "sppower_battery_charger_connected");
        let watts = get(charger, "sppower_ac_charger_watts");
        vec![
            Group::new(tr_later!("Battery"))
                .bar(
                    // Translators: How full a battery is
                    tr_later!("Level"),
                    level.map(|l| percent(l / 100.0)),
                    level.map(|l| l / 100.0),
                )
                .row(tr_later!("Status"), state)
                // Translators: Whether a disk works as it should
                .bar(tr_later!("Health"), left, share)
                .row(
                    // Translators: How worn the battery is
                    tr_later!("Condition"),
                    get(health, "sppower_battery_health"),
                )
                .row(
                    tr_later!("Cycle count"),
                    get(health, "sppower_battery_cycle_count"),
                )
                .row(tr_later!("Chip"), get(model, "sppower_battery_device_name"))
                .row(
                    tr_later!("Firmware"),
                    get(model, "sppower_battery_firmware_version"),
                )
                .private(
                    tr_later!("Serial number"),
                    get(model, "sppower_battery_serial_number"),
                ),
            Group::new(tr_later!("Power supply"))
                .row(
                    tr_later!("Status"),
                    is_plugged.then(|| tr!("Connected").to_owned()),
                )
                .row(tr_later!("Name"), get(charger, "sppower_ac_charger_name"))
                // Translators: Electrical power, such as in watts
                .row(tr_later!("Power"), watts.map(|w| format!("{w} W")))
                .private(
                    tr_later!("Serial number"),
                    get(charger, "sppower_ac_charger_serial_number"),
                ),
        ]
    }

    fn system(&self) -> Group {
        let software = |name| self.one("SPSoftwareDataType", name);
        let integrity = software("system_integrity").map(|state| match &*state {
            "integrity_enabled" => tr!("On").to_owned(),
            "integrity_disabled" => tr!("Off").to_owned(),
            _ => state,
        });
        Group::new(tr_later!("System"))
            .row(tr_later!("Operating system"), self.system_name())
            .row(tr_later!("Kernel"), software("kernel_version"))
            .row(tr_later!("Startup disk"), software("boot_volume"))
            .row(tr_later!("System Integrity Protection"), integrity)
            .row(
                tr_later!("Firmware"),
                self.one("SPHardwareDataType", "boot_rom_version"),
            )
            .private(tr_later!("User"), software("user_name"))
    }
}

fn card_name(card: &Value) -> Option<String> {
    get(card, "sppci_model").or_else(|| name_of(card))
}

fn speed(text: String) -> String {
    match &*text {
        "low_speed" => rate(1.5),
        "full_speed" => rate(12.0),
        "high_speed" => rate(480.0),
        "super_speed" => rate(5000.0),
        "super_speed_plus" => rate(10_000.0),
        _ => text.replace("Gb/s", "Gbit/s").replace("Mb/s", "Mbit/s"),
    }
}

/// How full the battery is in percent, and what it does, from a line such as
/// `-InternalBattery-0 (id=1)  78%; discharging; 5:21 remaining present: true`
fn power_now(text: &str) -> Option<(f64, String)> {
    let line = text.lines().find(|l| l.contains("InternalBattery"))?;
    let (before, after) = line.split_once("%;")?;
    let level = before.rsplit(|c: char| !c.is_ascii_digit()).next()?;
    let mut parts = after.split(';').map(str::trim);
    let state = match parts.next()? {
        "charged" => tr!("Full").to_owned(),
        "AC attached" => tr!("Plugged in, not charging").to_owned(),
        "charging" => tr!("Charging").to_owned(),
        "discharging" => tr!("Discharging").to_owned(),
        other => capital(other),
    };
    let left = parts.next().and_then(|p| p.split_once(" remaining"));
    let left = left.map(|(time, _)| time).filter(|t| *t != "0:00");
    let state = match left {
        // Translators: {state} is “Charging”, for example, and {time} is such as 5:21.
        Some(time) => tr!("{state}, {time} remaining", state, time),
        None => state,
    };
    Some((level.parse().ok()?, state))
}
