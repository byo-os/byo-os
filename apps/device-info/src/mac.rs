//! What macOS says: `system_profiler -json`, `sysctl` and a few other programs. Only their answers
//! are needed here, so this can be tried out anywhere.

use std::collections::HashMap;

use byo_kit::formats;
use serde_json::{Map, Value};

use crate::live::Live;
use crate::model::{Group, filled, hertz, memory};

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
        Value::Bool(is_so) => Some(if *is_so { "Yes" } else { "No" }.to_owned()),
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
            "TRUE" => "Yes".to_owned(),
            "FALSE" => "No".to_owned(),
            _ => text,
        };
    };
    if let Some(version) = rest.strip_prefix("metal") {
        let version = version.trim_start_matches("featureset").trim_matches('_');
        return format!("Metal {version}").trim_end().to_owned();
    }
    match rest {
        "builtin" => "Built-in".to_owned(),
        "usb" | "hdmi" | "pci" => rest.to_uppercase(),
        "displayport" => "DisplayPort".to_owned(),
        "bluetooth" | "airplay" | "virtual" | "aggregate" | "yes" | "no" | "on" | "off" => {
            capital(rest)
        }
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
            n if n.contains("book") => "Laptop",
            n if n.contains("imac") => "All in one",
            n if n.contains("virtual") => "Virtual machine",
            _ => "Desktop",
        };
        let cores = self.sysctl("hw.physicalcpu");
        let processor = self.chip().map(|chip| match cores {
            Some(cores) => format!("{chip} × {cores}"),
            None => chip,
        });
        let cards = self.all("SPDisplaysDataType").iter();
        let cards: Vec<String> = cards.filter_map(card_name).collect();
        vec![
            Group::new("This computer")
                .row("Model", name.or_else(|| self.sysctl("hw.model")))
                .row("Kind", kind.to_owned())
                .row(
                    "Model identifier",
                    hardware("machine_model").or_else(|| self.sysctl("hw.model")),
                )
                .row("Processor", processor)
                .row("Memory", self.installed())
                .row("Graphics", cards.join(", "))
                .row("Firmware", hardware("boot_rom_version"))
                .private("Model number", hardware("model_number"))
                .private("Serial number", hardware("serial_number"))
                .private("Hardware UUID", hardware("platform_UUID")),
            Group::new("System")
                .private(
                    "Name",
                    software("local_host_name").unwrap_or_else(|| live.host.clone()),
                )
                .row("Operating system", self.system_name())
                .row("Kernel", software("kernel_version"))
                .row("Uptime", live.up()),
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
            (name.unwrap_or_else(|| format!("Level {i}")), at)
        });
        levels.collect()
    }

    fn processor(&self, live: &Live) -> Vec<Group> {
        let count = |name: &str| self.sysctl(name).filter(|c| c != "0");
        let levels = self.levels();
        let mut main = Group::new("Processor")
            .row("Name", self.chip())
            .row("Architecture", std::env::consts::ARCH.to_owned())
            .row("Cores", count("hw.physicalcpu"))
            .row("Threads", count("hw.logicalcpu"))
            .row("Frequency", self.amount("hw.cpufrequency").map(hertz));
        for (name, at) in &levels {
            let label = format!("{name} cores");
            main = main.row(&label, count(&format!("{at}.physicalcpu")));
        }
        const CACHES: [(&str, &str); 4] = [
            ("l1icachesize", "L1 instruction"),
            ("l1dcachesize", "L1 data"),
            ("l2cachesize", "L2"),
            ("l3cachesize", "L3"),
        ];
        let mut caches = Group::new("Caches");
        for (key, label) in CACHES {
            if levels.is_empty() {
                let size = self.amount(&format!("hw.{key}"));
                caches = caches.row(label, size.map(memory));
            }
            for (name, at) in &levels {
                let size = self.amount(&format!("{at}.{key}"));
                caches = caches.row(&format!("{label}, {name}"), size.map(memory));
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
            Group::new("Features").row("Supported", features),
        ]
    }

    fn memory(&self, live: &Live) -> Vec<Group> {
        let kinds = self.all("SPMemoryDataType");
        let first = kinds.first().unwrap_or(&Value::Null);
        let mut groups = vec![
            Group::new("Memory")
                .row("Installed", self.installed())
                .row("Kind", get(first, "dimm_type"))
                .row("Manufacturer", get(first, "dimm_manufacturer")),
            live.in_memory(),
        ];
        // Only those with a processor from Intel have modules.
        for module in kinds.iter().flat_map(items) {
            let name = name_of(module).unwrap_or_else(|| "Module".into());
            groups.push(
                Group::new(name)
                    .row("Size", get(module, "dimm_size"))
                    .row("Kind", get(module, "dimm_type"))
                    .row("Speed", get(module, "dimm_speed"))
                    .row("Manufacturer", get(module, "dimm_manufacturer"))
                    .row("Part number", get(module, "dimm_part_number"))
                    .private("Serial number", get(module, "dimm_serial_number")),
            );
        }
        groups
    }

    fn graphics(&self) -> Vec<Group> {
        let cards = self.all("SPDisplaysDataType").iter().map(|card| {
            let get = |name: &str| get(card, name).map(plain);
            let metal = get("spdisplays_mtlgpufamilysupport").or_else(|| get("spdisplays_metal"));
            let memory = get("spdisplays_vram").or_else(|| get("spdisplays_vram_shared"));
            Group::new(card_name(card).unwrap_or_else(|| "Graphics".into()))
                .row("Manufacturer", get("spdisplays_vendor"))
                .row("Cores", get("sppci_cores"))
                .row("Metal", metal)
                .row("Memory", memory)
                .row("Connection", get("sppci_bus"))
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
                (true, _) => "On, main display",
                (_, true) => "On",
                _ => "Off",
            };
            let year = get("_spdisplays_display-year").filter(|y| y != "0");
            let serial = get("spdisplays_display-serial-number")
                .or_else(|| get("_spdisplays_display-serial-number"));
            Group::new(name_of(display).unwrap_or_else(|| "Display".into()))
                .row("Kind", get("spdisplays_display_type"))
                .row("Resolution", get("_spdisplays_pixels").map(times))
                .row("Scaled to", resolution.map(times))
                .row("Connection", get("spdisplays_connection_type"))
                .row("Status", state.to_owned())
                .row("Manufactured", year)
                .private("Serial number", serial.filter(|s| s != "0"))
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
            Group::new(name.unwrap_or_else(|| "Disk".into()))
                .row("Kind", "SSD (NVMe)".to_owned())
                .row("Size", size)
                .row("Health", get(disk, "smart_status"))
                .row("Device", get(disk, "bsd_name"))
                .row("Firmware", get(disk, "device_revision"))
                .private("Serial number", get(disk, "device_serial"))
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
                "ssd" => "SSD".to_owned(),
                "rotational" => "Hard disk".to_owned(),
                other => capital(other),
            });
            let place = match is_yes(drive, "is_internal_disk") {
                true => "Internal",
                false => "External",
            };
            groups.push(
                Group::new(name)
                    .row("Kind", kind)
                    .row("Location", place.to_owned())
                    .row("Connection", get(drive, "protocol"))
                    .row("Health", get(drive, "smart_status")),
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
        let mut groups: Vec<Group> = Vec::new();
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
                "Connected"
            } else {
                "Not connected"
            };
            let is_moving = traffic.received + traffic.sent > 0;
            let title = name_of(service).unwrap_or_else(|| "Network".into());
            let group = Group::new(format!("{title} ({interface})"))
                .row("Status", state.to_owned())
                .private("Addresses", addresses)
                .private("Router", inside("IPv4", "Router"))
                .private("DNS servers", inside("DNS", "ServerAddresses"))
                .row("Kind", on_air("spairport_network_phymode"))
                .row("Channel", on_air("spairport_network_channel"))
                .row("Signal and noise", on_air("spairport_signal_noise"))
                .row(
                    "Speed",
                    on_air("spairport_network_rate").map(|r| format!("{r} Mbit/s")),
                )
                .row(
                    "Security",
                    on_air("spairport_security_mode").map(|s| s.replace("Wpa", "WPA")),
                )
                .row(
                    "Received",
                    is_moving.then(|| formats::bytes(traffic.received)),
                )
                .row("Sent", is_moving.then(|| formats::bytes(traffic.sent)))
                .private(
                    "MAC address",
                    inside("Ethernet", "MAC Address").or(traffic.hardware),
                );
            groups.push(group);
        }
        // Those that are used come first, and stay in their order otherwise.
        groups.sort_by_key(|g| g.value("Status") != Some("Connected"));
        groups
    }

    fn bluetooth(&self) -> Vec<Group> {
        let mut groups = Vec::new();
        for answer in self.all("SPBluetoothDataType") {
            let adapter = answer.get("controller_properties").unwrap_or(&Value::Null);
            let get_plain = |name: &str| get(adapter, name).map(plain);
            groups.push(
                Group::new("Adapter")
                    .row("Status", get_plain("controller_state"))
                    .row("Chip", get_plain("controller_chipset"))
                    .row("Firmware", get_plain("controller_firmwareVersion"))
                    .row("Connection", get_plain("controller_transport"))
                    .private("MAC address", get(adapter, "controller_address")),
            );
            for (list, state) in [
                ("device_connected", "Connected"),
                ("device_not_connected", "Not connected"),
            ] {
                let devices = answer.get(list).and_then(Value::as_array);
                // Each is an object with only one entry, which has the name.
                let devices = devices.into_iter().flatten().filter_map(Value::as_object);
                for (name, device) in devices.flatten() {
                    let charge = [
                        ("device_batteryLevelMain", ""),
                        ("device_batteryLevelLeft", "left "),
                        ("device_batteryLevelRight", "right "),
                        ("device_batteryLevelCase", "case "),
                    ];
                    let charge = charge
                        .iter()
                        .filter_map(|(key, part)| Some(format!("{part}{}", get(device, key)?)));
                    let charge: Vec<_> = charge.collect();
                    groups.push(
                        Group::new(name)
                            .row("Status", state.to_owned())
                            .row("Kind", get(device, "device_minorType"))
                            .row("Battery", capital(&charge.join(", ")))
                            .row("Firmware", get(device, "device_firmwareVersion"))
                            .private("MAC address", get(device, "device_address")),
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
                (true, true) => "Output and input",
                (true, false) => "Output",
                (false, true) => "Input",
                _ => "",
            };
            let rate = get("coreaudio_device_srate").and_then(|r| r.parse::<f64>().ok());
            Group::new(name_of(device).unwrap_or_else(|| "Sound".into()))
                .row("Default for", used.to_owned())
                .row("Manufacturer", get("coreaudio_device_manufacturer"))
                .row("Connection", get("coreaudio_device_transport"))
                .row("Output channels", get("coreaudio_device_output"))
                .row("Input channels", get("coreaudio_device_input"))
                .row("Sample rate", rate.map(|r| format!("{} kHz", r / 1000.0)))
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
                let group = Group::new(name_of(device).unwrap_or_else(|| "Unknown device".into()))
                    .row("Manufacturer", maker)
                    .row(
                        "Speed",
                        either("device_speed", "USBDeviceKeyLinkSpeed").map(speed),
                    )
                    .row("Version", get(device, "bcd_device"))
                    .row("ID", number)
                    .private(
                        "Serial number",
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
            Group::new(name_of(device).unwrap_or_else(|| "Unknown device".into()))
                .row("Kind", get("sppci_device_type"))
                .row("Slot", get("sppci_slot_name"))
                .row("Driver", get("sppci_driver_installed"))
                .row("Link speed", get("sppci_link-speed"))
                .row("Link width", get("sppci_link-width"))
                .row("Manufacturer", get("sppci_vendor-id"))
                .row("ID", get("sppci_device-id"))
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
                (Some(1), Some(1 | 2)) => "Mouse or trackpad",
                (Some(1), Some(4 | 5)) => "Game controller",
                (Some(1), Some(6 | 7)) => "Keyboard",
                (Some(13), _) => "Touch or pen",
                _ => continue,
            };
            let Some(name) = get(device, "Product") else {
                continue;
            };
            // One device can be several things.
            if let Some(known) = groups.iter_mut().find(|g| g.title == name) {
                let kinds = &mut known.rows[0].value;
                if !kinds.contains(kind) {
                    *kinds = format!("{kinds}, {}", kind.to_lowercase());
                }
                continue;
            }
            let group = Group::new(name)
                .row("Kind", kind.to_owned())
                .row("Connection", get(device, "Transport"))
                .row("Manufacturer", get(device, "Manufacturer"))
                .private("Serial number", get(device, "SerialNumber"));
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
            None if is_yes(charge, "sppower_battery_fully_charged") => "Full".to_owned(),
            None if is_yes(charge, "sppower_battery_is_charging") => "Charging".to_owned(),
            None => String::new(),
        };
        let left = get(health, "sppower_battery_health_maximum_capacity");
        let share = left.as_ref().and_then(|c| {
            let percent: f64 = c.trim_end_matches('%').trim().parse().ok()?;
            Some(percent / 100.0)
        });
        let charger = all.iter().find(|v| {
            let name = name_of(v).unwrap_or_default();
            name.contains("charger")
        });
        let charger = charger.unwrap_or(&Value::Null);
        let is_plugged = is_yes(charger, "sppower_battery_charger_connected");
        let watts = get(charger, "sppower_ac_charger_watts");
        vec![
            Group::new("Battery")
                .bar(
                    "Level",
                    level.map(|l| format!("{l:.0}%")),
                    level.map(|l| l / 100.0),
                )
                .row("Status", state)
                .bar("Health", left, share)
                .row("Condition", get(health, "sppower_battery_health"))
                .row("Cycle count", get(health, "sppower_battery_cycle_count"))
                .row("Chip", get(model, "sppower_battery_device_name"))
                .row("Firmware", get(model, "sppower_battery_firmware_version"))
                .private("Serial number", get(model, "sppower_battery_serial_number")),
            Group::new("Power supply")
                .row("Status", is_plugged.then(|| "Connected".to_owned()))
                .row("Name", get(charger, "sppower_ac_charger_name"))
                .row("Power", watts.map(|w| format!("{w} W")))
                .private(
                    "Serial number",
                    get(charger, "sppower_ac_charger_serial_number"),
                ),
        ]
    }

    fn system(&self) -> Group {
        let software = |name| self.one("SPSoftwareDataType", name);
        let integrity = software("system_integrity").map(|state| match &*state {
            "integrity_enabled" => "On".to_owned(),
            "integrity_disabled" => "Off".to_owned(),
            _ => state,
        });
        Group::new("System")
            .row("Operating system", self.system_name())
            .row("Kernel", software("kernel_version"))
            .row("Startup disk", software("boot_volume"))
            .row("System Integrity Protection", integrity)
            .row(
                "Firmware",
                self.one("SPHardwareDataType", "boot_rom_version"),
            )
            .private("User", software("user_name"))
    }
}

fn card_name(card: &Value) -> Option<String> {
    get(card, "sppci_model").or_else(|| name_of(card))
}

fn speed(text: String) -> String {
    match &*text {
        "low_speed" => "1.5 Mbit/s".to_owned(),
        "full_speed" => "12 Mbit/s".to_owned(),
        "high_speed" => "480 Mbit/s".to_owned(),
        "super_speed" => "5 Gbit/s".to_owned(),
        "super_speed_plus" => "10 Gbit/s".to_owned(),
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
        "charged" => "Full".to_owned(),
        "AC attached" => "Plugged in, not charging".to_owned(),
        other => capital(other),
    };
    let left = parts.next().and_then(|p| p.split_once(" remaining"));
    let left = left.map(|(time, _)| time).filter(|t| *t != "0:00");
    let state = match left {
        Some(time) => format!("{state}, {time} remaining"),
        None => state,
    };
    Some((level.parse().ok()?, state))
}
