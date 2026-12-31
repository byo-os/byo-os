use byo::parser::parse;
use byo_kit::out::test_out;

use super::*;
use crate::edid::Edid;
use crate::ids::Ids;
use crate::linux::Linux;
use crate::live::{Disk, Live, Traffic};
use crate::mac::Mac;

/// A folder that is gone in the end
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let id = std::process::id();
        let path = std::env::temp_dir().join(format!("byo-device-info-{name}-{id}"));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn put(&self, path: &str, data: impl AsRef<[u8]>) {
        let path = self.0.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, data).unwrap();
    }

    /// Several files in one folder, each with one line
    fn fill(&self, folder: &str, files: &[(&str, &str)]) {
        for (name, text) in files {
            self.put(&format!("{folder}/{name}"), format!("{text}\n"));
        }
    }

    fn link(&self, path: &str, target: &str) {
        let path = self.0.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(target, path).unwrap();
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// All values as text, one per line
fn text(groups: &[Group]) -> String {
    let mut text = String::new();
    for group in groups {
        text += &format!("[{}]\n", group.title);
        for row in &group.rows {
            text += &format!("{}: {}\n", row.label, row.value);
        }
    }
    text
}

#[track_caller]
fn has_all(text: &str, all: &[&str]) {
    for one in all {
        assert!(text.contains(one), "{one:?} isn't in\n{text}");
    }
}

fn live() -> Live {
    let disk = |name: &str, mount: &str, format: &str| Disk {
        name: name.into(),
        mount: mount.into(),
        format: format.into(),
        total: 500_000_000_000,
        available: 125_000_000_000,
        ..Disk::default()
    };
    let traffic = Traffic {
        addresses: vec!["192.0.2.20".into()],
        hardware: None,
        received: 1_500_000,
        sent: 20_000,
    };
    let networks = ["wlan0", "en0"].map(|n| (n.to_owned(), traffic.clone()));
    Live {
        uptime: 93_780,
        cores: vec![0.5, 0.25],
        load: [0.5, 1.0, 1.25],
        memory: 32_800_000_000,
        used: 8_200_000_000,
        disks: vec![
            disk("/dev/nvme0n1p2", "/home", "btrfs"),
            disk("/dev/nvme0n1p2", "/", "btrfs"),
            disk("tmpfs", "/tmp", "tmpfs"),
        ],
        networks: networks.into(),
        temperatures: vec![("PMU tdie1".into(), 48.4)],
        ..Live::default()
    }
}

const PCI: &str = "\
# A comment
8086  Intel Corporation
\t2723  Wi-Fi 6 AX200
\t\t8086 0084  Wi-Fi 6 AX200NGW
\ta370  Something else
1002  Advanced Micro Devices, Inc. [AMD/ATI]
\t73ff  Navi 23 [Radeon RX 6600/6600 XT/6600M]
C 02  Network controller
\t80  Network controller
C 03  Display controller
\t00  VGA compatible controller
\t\t00  VGA controller
";

const USB: &str = "\
046d  Logitech, Inc.
\tc548  Logi Bolt Receiver
C 03  Human Interface Device
\t00  No Subclass
AT 0100  USB Streaming
HID 21  HID
L 0001  Arabic
\t01  Saudi Arabia
";

#[test]
fn tables_of_ids() {
    let pci = Ids::parse(PCI);
    assert_eq!(pci.device(0x8086, 0x2723).unwrap(), "Wi-Fi 6 AX200");
    assert_eq!(pci.maker(0x8086).unwrap(), "Intel Corporation");
    assert_eq!(pci.device(0x8086, 0x0084), None);
    assert_eq!(pci.class(3, Some(0)).unwrap(), "VGA compatible controller");
    assert_eq!(pci.class(3, Some(9)).unwrap(), "Display controller");
    let usb = Ids::parse(USB);
    assert_eq!(usb.class(3, None).unwrap(), "Human Interface Device");
    assert_eq!(usb.class(3, Some(1)).unwrap(), "Human Interface Device");
    assert_eq!(usb.maker(1), None);
}

/// 2560 × 1440 at 60 Hz, as displays say it
fn edid() -> Vec<u8> {
    let mut data = vec![0u8; 128];
    data[..8].copy_from_slice(&[0, 255, 255, 255, 255, 255, 255, 0]);
    // DEL
    data[8..10].copy_from_slice(&[0x10, 0xac]);
    data[17] = 30;
    data[21] = 60;
    data[22] = 34;
    data[54..66].copy_from_slice(&[
        0x56, 0x5e, 0x00, 0xa0, 0xa0, 0xa0, 0x29, 0x50, 0x30, 0x20, 0x35, 0x00,
    ]);
    data[72..90].copy_from_slice(b"\0\0\0\xff\0ABC123\n      ");
    data[90..108].copy_from_slice(b"\0\0\0\xfc\0DELL U2720\n  ");
    data
}

#[test]
fn what_displays_say() {
    let read = Edid::read(&edid()).unwrap();
    assert_eq!(read.maker, "DEL");
    assert_eq!(read.name.as_deref(), Some("DELL U2720"));
    assert_eq!(read.serial.as_deref(), Some("ABC123"));
    assert_eq!(read.year, Some(2020));
    let (width, height, rate) = read.mode.unwrap();
    assert_eq!((width, height, rate.round()), (2560, 1440, 60.0));
    assert_eq!(read.diagonal().unwrap().round(), 27.0);
    assert_eq!(Edid::read(&[0; 128]), None);
    assert_eq!(Edid::read(&[]), None);
}

fn laptop(name: &str) -> Folder {
    let root = Folder::new(name);
    root.put("usr/share/hwdata/pci.ids", PCI);
    root.put("usr/share/misc/usb.ids", USB);
    root.put("usr/share/hwdata/pnp.ids", "DEL\tDell Inc.\n");
    root.fill(
        "sys/class/dmi/id",
        &[
            ("sys_vendor", "LENOVO"),
            ("product_name", "21CB000000"),
            ("product_version", "ThinkPad X1 Carbon Gen 10"),
            ("product_serial", "SAMPLE1"),
            ("board_name", "Default string"),
            ("bios_vendor", "LENOVO"),
            ("bios_version", "N3AET80W (1.45 )"),
            ("chassis_type", "10"),
        ],
    );
    root.put(
        "etc/os-release",
        "NAME=\"Fedora Linux\"\nVERSION_ID=41\nPRETTY_NAME=\"Fedora Linux 41\"\n",
    );
    root.fill(
        "proc/sys/kernel",
        &[("osrelease", "6.12.4"), ("hostname", "sample")],
    );
    root.put(
        "proc/cpuinfo",
        "processor\t: 0\nvendor_id\t: GenuineIntel\ncpu family\t: 6\nmodel\t\t: 154\n\
         model name\t: 12th Gen Intel(R) Core(TM) i7-1260P CPU @ 2.10GHz\nstepping\t: 3\n\
         flags\t\t: fpu sse sse2 avx2\n\n",
    );
    root.put("sys/devices/system/cpu/online", "0-1\n");
    for (cpu, most, now) in [(0, "4700000", "3400000"), (1, "3400000", "800000")] {
        let folder = format!("sys/devices/system/cpu/cpu{cpu}");
        root.fill(
            &folder,
            &[
                ("topology/core_id", &*cpu.to_string()),
                ("topology/physical_package_id", "0"),
                ("cpufreq/cpuinfo_max_freq", most),
                ("cpufreq/scaling_cur_freq", now),
                ("cpufreq/scaling_governor", "powersave"),
                ("cache/index0/level", "1"),
                ("cache/index0/type", "Data"),
                ("cache/index0/size", "48K"),
                ("cache/index0/shared_cpu_list", &*cpu.to_string()),
                ("cache/index1/level", "3"),
                ("cache/index1/type", "Unified"),
                ("cache/index1/size", "18432K"),
                ("cache/index1/shared_cpu_list", "0-1"),
            ],
        );
    }
    root.put(
        "proc/meminfo",
        "MemTotal:       32031250 kB\nMemFree: 1 kB\nCached:          4194304 kB\n",
    );
    root.put(
        "run/udev/data/+dmi:id",
        "E:MEMORY_ARRAY_NUM_DEVICES=2\nE:MEMORY_DEVICE_0_LOCATOR=DIMM A\n\
         E:MEMORY_DEVICE_0_SIZE=34359738368\nE:MEMORY_DEVICE_0_TYPE=DDR5\n\
         E:MEMORY_DEVICE_0_FORM_FACTOR=SODIMM\nE:MEMORY_DEVICE_0_SPEED_MTS=5600\n\
         E:MEMORY_DEVICE_0_SERIAL_NUMBER=SAMPLE2\nE:MEMORY_DEVICE_1_PRESENT=0\n",
    );
    // The graphics card
    let gpu = "sys/devices/pci0000:00/0000:03:00.0";
    root.fill(
        gpu,
        &[
            ("vendor", "0x1002"),
            ("device", "0x73ff"),
            ("class", "0x030000"),
            ("current_link_speed", "16.0 GT/s PCIe"),
            ("current_link_width", "8"),
            ("mem_info_vram_total", "8573157376"),
            ("mem_info_vram_used", "2143289344"),
            ("gpu_busy_percent", "12"),
        ],
    );
    root.link(&format!("{gpu}/driver"), "../../../bus/pci/drivers/amdgpu");
    root.link(
        "sys/class/drm/card1/device",
        "../../../devices/pci0000:00/0000:03:00.0",
    );
    root.link(
        "sys/bus/pci/devices/0000:03:00.0",
        "../../../devices/pci0000:00/0000:03:00.0",
    );
    root.put("sys/class/drm/renderD128/dev", "");
    root.put(
        "usr/share/vulkan/icd.d/radeon_icd.x86_64.json",
        r#"{"ICD": {"api_version": "1.4.305", "library_path": "/x.so"}, "file_format_version": "1.0.0"}"#,
    );
    root.fill(
        "sys/class/drm/card1-DP-1",
        &[("status", "connected"), ("enabled", "enabled")],
    );
    root.put("sys/class/drm/card1-DP-1/edid", edid());
    root.fill(
        "sys/class/drm/card1-HDMI-A-1",
        &[("status", "disconnected")],
    );
    // Disks
    root.fill(
        "sys/block/nvme0n1",
        &[
            ("size", "1000215216"),
            ("queue/rotational", "0"),
            ("removable", "0"),
            ("device/model", "Samsung SSD 980 PRO 500GB"),
            ("device/serial", "SAMPLE3"),
            ("nvme0n1p1/partition", "1"),
            ("nvme0n1p1/size", "2097152"),
        ],
    );
    root.fill("sys/block/sr0", &[("size", "0")]);
    root.fill("sys/block/loop0", &[("size", "100")]);
    // Networks
    let wifi = "sys/devices/pci0000:00/0000:00:14.3";
    root.fill(wifi, &[("vendor", "0x8086"), ("device", "0x2723")]);
    root.link(
        &format!("{wifi}/driver"),
        "../../../bus/pci/drivers/iwlwifi",
    );
    root.fill(
        "sys/class/net/wlan0",
        &[
            ("operstate", "up"),
            ("address", "02:00:00:00:00:09"),
            ("mtu", "1500"),
            ("wireless/x", ""),
        ],
    );
    root.link(
        "sys/class/net/wlan0/device",
        "../../../devices/pci0000:00/0000:00:14.3",
    );
    root.fill("sys/class/net/lo", &[("operstate", "unknown")]);
    root.fill("sys/class/net/veth12", &[("operstate", "up")]);
    root.put(
        "proc/net/wireless",
        "Inter-| sta-|\n face | tus |\n wlan0: 0000   54.  -56.  -256        0\n",
    );
    root.put(
        "proc/net/route",
        "Iface\tDestination\tGateway\nwlan0\t00000000\t010200C0\t0003\nwlan0\t000200C0\t00000000\n",
    );
    root.put("etc/resolv.conf", "# x\nnameserver 192.0.2.53\n");
    root
}

#[test]
fn linux() {
    let root = laptop("linux");
    root.put(
        "proc/asound/cards",
        " 0 [PCH            ]: HDA-Intel - HDA Intel PCH\n                      HDA Intel PCH at 0x6000 irq 145\n",
    );
    root.put(
        "proc/asound/card0/codec#0",
        "Codec: Realtek ALC287\nAddress: 0\n",
    );
    root.fill(
        "sys/bus/usb/devices/3-2",
        &[
            ("idVendor", "046d"),
            ("idProduct", "c548"),
            ("product", "USB Receiver"),
            ("manufacturer", "Logitech"),
            ("bDeviceClass", "00"),
            ("speed", "12"),
            ("bMaxPower", "98mA"),
            ("3-2:1.0/bInterfaceClass", "03"),
        ],
    );
    root.fill("sys/bus/usb/devices/usb3", &[("product", "xHCI")]);
    root.put(
        "proc/bus/input/devices",
        "I: Bus=0011 Vendor=0001 Product=0001 Version=ab83\nN: Name=\"AT Translated Set 2 keyboard\"\n\
         P: Phys=isa0060/serio0/input0\nU: Uniq=\nH: Handlers=sysrq kbd event3 leds \n\n\
         I: Bus=0003 Vendor=046d Product=c548 Version=0111\nN: Name=\"Logitech USB Receiver Mouse\"\n\
         H: Handlers=mouse2 event9 \n\n",
    );
    root.fill(
        "sys/class/power_supply/BAT0",
        &[
            ("type", "Battery"),
            ("capacity", "80"),
            ("status", "Discharging"),
            ("energy_full", "51300000"),
            ("energy_full_design", "57000000"),
            ("cycle_count", "123"),
            ("power_now", "7250000"),
            ("serial_number", "4711"),
        ],
    );
    root.fill(
        "sys/class/power_supply/AC",
        &[("type", "Mains"), ("online", "0")],
    );
    root.fill(
        "sys/class/hwmon/hwmon2",
        &[
            ("name", "coretemp"),
            ("temp1_input", "50000"),
            ("temp1_label", "Package id 0"),
            ("temp1_crit", "100000"),
        ],
    );
    root.fill(
        "sys/class/hwmon/hwmon10",
        &[("name", "thinkpad"), ("fan1_input", "2650")],
    );
    let linux = Linux::new(&root.0);
    let live = live();
    let get = |section: &str| text(&linux.section(section, &live));

    has_all(
        &get("overview"),
        &[
            "Model: LENOVO ThinkPad X1 Carbon Gen 10 (21CB000000)\n",
            "Kind: Laptop\n",
            "Processor: 12th Gen Intel Core i7-1260P × 2\n",
            "Memory: 32 GB\n",
            "Graphics: Radeon RX 6600/6600 XT/6600M\n",
            "Operating system: Fedora Linux 41\n",
            "Kernel: Linux 6.12.4\n",
            "Uptime: 1 day, 2 hours\n",
        ],
    );
    assert!(!get("overview").contains("Default string"));
    has_all(
        &get("processor"),
        &[
            "Version: Family 6, model 154, stepping 3\n",
            "Cores: 2\nThreads: 2\n",
            "Maximum frequency: 4.70 GHz, 3.40 GHz\n",
            "In use: 38%\n",
            "L1 data: 2 × 48 KB\nL3: 18 MB\n",
            "Core 1: 3.40 GHz, 50%\nCore 2: 800 MHz, 25%\n",
            "Supported: fpu sse sse2 avx2\n",
        ],
    );
    has_all(
        &get("memory"),
        &[
            "Installed: 32 GB\nKind: DDR5 SODIMM\n",
            "In use: 7.64 GB of 30.5 GB\n",
            "Cached files: 4 GB\n",
            "[Module DIMM A]\nSize: 32 GB\nKind: DDR5\nSpeed: 5600 MT/s\n",
        ],
    );
    has_all(
        &get("graphics"),
        &[
            "[Radeon RX 6600/6600 XT/6600M]\n",
            "Driver: amdgpu\n",
            "In use: 12%\n",
            "Bus: 16.0 GT/s PCIe × 8\n",
            "ID: 1002:73ff\n",
            "[Vulkan]\nradeon: Vulkan 1.4.305\n",
        ],
    );
    let displays = get("displays");
    has_all(
        &displays,
        &[
            "[DELL U2720]\nManufacturer: Dell Inc.\nNative resolution: 2560 × 1440, 60 Hz\n",
            "Connected to: DP-1\nStatus: On\n",
        ],
    );
    assert!(!displays.contains("HDMI"), "{displays}");
    let storage = get("storage");
    has_all(
        &storage,
        &[
            "[System]\nIn use: 375 of 500 GB\nAvailable: 125 GB\n",
            "[Samsung SSD 980 PRO 500GB]\nKind: SSD (NVMe)\nSize: 512 GB\n",
            "Partition nvme0n1p1: 1.1 GB\n",
        ],
    );
    assert!(
        !storage.contains("Home folders") && !storage.contains("tmpfs"),
        "it is the same disk: {storage}"
    );
    assert!(!storage.contains("sr0") && !storage.contains("loop0"));
    let network = get("network");
    has_all(
        &network,
        &[
            "[Wi-Fi (wlan0)]\nStatus: Connected\nAddresses: 192.0.2.20\nRouter: 192.0.2.1\n",
            "Signal: -56 dBm\nReceived: 1.5 MB\nSent: 20.0 KB\n",
            "Device: Wi-Fi 6 AX200\nManufacturer: Intel Corporation\nDriver: iwlwifi\n",
            "DNS servers: 192.0.2.53\n",
        ],
    );
    assert!(!network.contains("veth") && !network.contains("lo)"));
    has_all(
        &get("sound"),
        &["[HDA Intel PCH]\nChips: Realtek ALC287\nDriver: HDA-Intel\n"],
    );
    let usb = get("usb");
    has_all(
        &usb,
        &[
            "[USB Receiver]\nKind: Human Interface Device\nManufacturer: Logitech\n",
            "Model: Logi Bolt Receiver\nSpeed: 12 Mbit/s\nPower: 98mA\n",
            "ID: 046d:c548\nPort: 3-2\n",
        ],
    );
    assert!(!usb.contains("xHCI"));
    has_all(
        &get("pci"),
        &[
            "Kind: VGA compatible controller\n",
            "Address: 0000:03:00.0\n",
        ],
    );
    has_all(
        &get("input"),
        &[
            "[AT Translated Set 2 keyboard]\nKind: Keyboard\nConnection: Built-in\n",
            "[Logitech USB Receiver Mouse]\nKind: Mouse\nConnection: USB\n",
        ],
    );
    has_all(
        &get("battery"),
        &[
            "Level: 80%\nStatus: Discharging\nHealth: 90%\n",
            "Full charge capacity: 51.3 of 57.0 Wh\nCycle count: 123\nPower: 7.2 W\n",
            "[Power supply (AC)]\nStatus: Not connected\n",
        ],
    );
    has_all(
        &get("sensors"),
        &["[Processor (coretemp)]\nPackage id 0: 50 °C\n[thinkpad]\nFan 1: 2650 rpm\n"],
    );
    let sensors = linux.section("sensors", &live);
    assert_eq!(sensors[0].rows[0].share, Some(0.5));
    has_all(&get("software"), &["Version: 41\n"]);
    assert!(get("bluetooth").is_empty());
}

#[test]
fn an_empty_computer() {
    let root = Folder::new("empty");
    let linux = Linux::new(&root.0);
    let mac = Mac::default();
    for (section, ..) in SECTIONS {
        let count = |groups: Vec<Group>| groups.iter().filter(|g| g.rows.is_empty()).count();
        assert_eq!(count(linux.section(section, &Live::default())), 0);
        assert_eq!(count(mac.section(section, &Live::default())), 0);
    }
}

fn mac() -> Mac {
    let mut mac = Mac::default();
    mac.learn(include_str!("samples/hardware.json"));
    mac.learn(include_str!("samples/devices.json"));
    mac.learn("not JSON");
    mac.learn_sysctl(include_str!("samples/sysctl.txt"));
    mac.learn_input(
        r#"{"Product":"Apple Internal Keyboard / Trackpad","PrimaryUsagePage":1,"PrimaryUsage":6,"Transport":"FIFO"}
{"Product":"Apple Internal Keyboard / Trackpad","PrimaryUsagePage":1,"PrimaryUsage":2,"Transport":"FIFO"}
{"Product":"Sensor","PrimaryUsagePage":65280,"PrimaryUsage":5}
"#,
    );
    mac
}

#[test]
fn a_mac() {
    let mut mac = mac();
    let mut live = live();
    live.memory = 18 << 30;
    live.used = 9 << 30;
    live.disks = vec![
        Disk {
            name: "Macintosh HD".into(),
            mount: "/System/Volumes/Data".into(),
            ..live.disks[1].clone()
        },
        Disk {
            name: "Macintosh HD".into(),
            format: "apfs".into(),
            ..live.disks[1].clone()
        },
    ];
    let get = |mac: &Mac, section: &str| text(&mac.section(section, &live));
    has_all(
        &get(&mac, "overview"),
        &[
            "Model: MacBook Pro\nKind: Laptop\nModel identifier: Mac15,6\n",
            "Processor: Apple M3 Pro × 11\nMemory: 18 GB\nGraphics: Apple M3 Pro\n",
            "Name: sample-mac\nOperating system: macOS 15.3 (24D60)\nKernel: Darwin 24.3.0\n",
        ],
    );
    has_all(
        &get(&mac, "processor"),
        &[
            "Performance cores: 5\nEfficiency cores: 6\n",
            "L2, Performance: 16 MB\nL2, Efficiency: 4 MB\n",
            "Supported: AES BF16\n",
        ],
    );
    has_all(
        &get(&mac, "memory"),
        &[
            "Kind: LPDDR5\nManufacturer: Hynix\n",
            "In use: 9 GB of 18 GB\n",
        ],
    );
    has_all(
        &get(&mac, "graphics"),
        &["Manufacturer: Apple\nCores: 14\nMetal: Metal 3\nConnection: Built-in\n"],
    );
    has_all(
        &get(&mac, "displays"),
        &[
            "[Color LCD]\nKind: Built in liquid retina xdr\nResolution: 3024 × 1964\n",
            "Scaled to: 1512 × 982 @ 120.00Hz\n",
            "Status: On, main display\n",
        ],
    );
    let storage = get(&mac, "storage");
    has_all(
        &storage,
        &[
            "[Macintosh HD]\nIn use: 375 of 500 GB\n",
            "[APPLE SSD AP0512Z]\nKind: SSD (NVMe)\nSize: 500 GB\nHealth: Verified\n",
            "[Portable SSD T7]\nKind: SSD\nLocation: External\n",
        ],
    );
    assert_eq!(storage.matches("[Macintosh HD]").count(), 1, "{storage}");
    let network = get(&mac, "network");
    assert!(network.starts_with("[Wi-Fi (en0)]\n"), "{network}");
    has_all(
        &network,
        &[
            "Router: 192.0.2.1\nDNS servers: 192.0.2.1, 192.0.2.2\nKind: 802.11ax\n",
            "Speed: 1200 Mbit/s\nSecurity: WPA3 transition\n",
            "[Thunderbolt Bridge (bridge0)]\nStatus: Not connected\n",
        ],
    );
    assert!(!network.contains("Sample network"));
    has_all(
        &get(&mac, "bluetooth"),
        &[
            "[Adapter]\nStatus: On\n",
            "[Sample AirPods]\nStatus: Connected\nKind: Headphones\nBattery: Left 80%, right 75%\n",
            "[Sample Keyboard]\nStatus: Not connected\n",
        ],
    );
    has_all(
        &get(&mac, "sound"),
        &[
            "[MacBook Pro Microphone]\nDefault for: Input\n",
            "Output channels: 2\nSample rate: 44.1 kHz\n",
        ],
    );
    has_all(
        &get(&mac, "usb"),
        &[
            "[USB2.0 Hub]\nSpeed: 480 Mbit/s\n",
            "[USB Receiver]\nManufacturer: Logitech\nSpeed: 12 Mbit/s\nVersion: 5.02\nID: 046d:c548\n",
        ],
    );
    assert!(get(&mac, "pci").is_empty());
    assert_eq!(
        get(&mac, "input"),
        "[Apple Internal Keyboard / Trackpad]\nKind: Keyboard, mouse or trackpad\n\
         Connection: FIFO\n"
    );
    has_all(&get(&mac, "sensors"), &["PMU tdie1: 48 °C\n"]);
    has_all(
        &get(&mac, "software"),
        &["Startup disk: Macintosh HD\nSystem Integrity Protection: On\n"],
    );
    has_all(
        &get(&mac, "battery"),
        &[
            "Level: 78%\nStatus: Charging\nHealth: 97%\nCondition: Good\nCycle count: 45\n",
            "Name: 70W USB-C Power Adapter\nPower: 70 W\n",
        ],
    );
    mac.learn_power(
        "Now drawing from 'Battery Power'\n -InternalBattery-0 (id=1234)\t64%; discharging; 5:21 remaining present: true\n"
            .into(),
    );
    has_all(
        &get(&mac, "battery"),
        &["Level: 64%\nStatus: Discharging, 5:21 remaining\n"],
    );
}

#[test]
fn newer_usb() {
    let mut mac = Mac::default();
    mac.learn(
        r#"{"SPUSBHostDataType": [{"_name": "USB31Bus", "_items": [{"_name": "Portable SSD",
            "USBDeviceKeyLinkSpeed": "10 Gb/s", "USBDeviceKeyProductID": "0x4001",
            "USBDeviceKeyVendorID": "0x04e8", "USBDeviceKeyVendorName": "Samsung",
            "USBDeviceKeySerialNumber": "SAMPLE4"}]}]}"#,
    );
    let usb = mac.section("usb", &Live::default());
    has_all(
        &text(&usb),
        &["[Portable SSD]\nManufacturer: Samsung\nSpeed: 10 Gbit/s\nID: 04e8:4001\n"],
    );
    assert!(usb[0].rows.last().unwrap().is_private);
}

#[test]
fn how_values_are_written() {
    assert_eq!(model::memory(1536 << 20), "1.5 GB");
    assert_eq!(model::hertz(3_400_000_000), "3.40 GHz");
    assert_eq!(model::duration(59), "Less than a minute");
    assert_eq!(model::duration(3660), "1 hour, 1 minute");
    assert_eq!(model::duration(200_000), "2 days, 7 hours");
    let version = |text| gather::version_in(text);
    assert_eq!(version("mpv v0.38.0 Copyright ©").unwrap(), "0.38.0");
    assert_eq!(
        version("The X.Org Foundation Xwayland Version 23.2.6 (12302006)").unwrap(),
        "23.2.6"
    );
    assert_eq!(version("nothing"), None);
}

fn sample() -> Vec<(&'static str, Vec<Group>)> {
    vec![
        (
            "overview",
            vec![
                Group::new("This computer")
                    .row("Model", "Sample".to_owned())
                    .private("Serial number", "S1".to_owned()),
            ],
        ),
        (
            "storage",
            vec![
                Group::new("System")
                    .bar("In use", "1 GB of 2 GB".to_owned(), Some(0.5))
                    .row("Format", "ext4".to_owned()),
                Group::new("Other").private("Serial number", "S2".to_owned()),
            ],
        ),
    ]
}

#[test]
fn finding_and_copying() {
    let sections = sample();
    let found = model::search(&sections, "serial");
    assert_eq!(found.len(), 2);
    assert_eq!(found[1].title, "Storage › Other");
    let found = model::search(&sections, "STORAGE form");
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].rows[0].0, 1);
    assert!(model::search(&sections, "storage nothing").is_empty());

    let shown = model::show("storage", &sections[1].1);
    let lines = model::lines(&shown, 40);
    assert_eq!(lines.len(), 5);
    let copy = |text: &str| model::copy(&shown, &lines, &byo_kit::ranges::read(text, lines.len()));
    assert_eq!(copy("2"), "ext4");
    assert_eq!(copy("1-2"), "In use: 1 GB of 2 GB\nFormat: ext4\n");
    assert_eq!(copy("0"), "System\nIn use: 1 GB of 2 GB\nFormat: ext4\n");
    assert_eq!(copy("0 1"), copy("0"));
    assert!(copy("all").ends_with("\n\nOther\nSerial number: S2\n"));
    assert_eq!(copy(""), "");
    assert_eq!(copy("7-90"), "");

    let long = Group::new("").row("Supported", "aaaa bbbb cccc dddddddddddd".to_owned());
    let shown = model::show("processor", &[long]);
    let lines = model::lines(&shown, 9);
    let texts: Vec<_> = lines.iter().map(|l| &*l.text).collect();
    assert_eq!(texts, ["aaaa bbbb", "cccc", "ddddddddd", "ddd"]);
    assert_eq!(
        model::copy(&shown, &lines, &[1, 2]),
        "aaaa bbbb cccc dddddddddddd"
    );
}

#[test]
fn reports() {
    let sections = sample();
    let report = model::report_text(&sections, "today", false);
    assert!(!report.contains("S1") && !report.contains("S2"), "{report}");
    assert!(!report.contains("Other"), "nothing is left in it: {report}");
    has_all(
        &report,
        &["Storage\n=======\n\nSystem\n  In use: 1 GB of 2 GB\n  Format: ext4\n"],
    );
    has_all(
        &model::report_text(&sections, "today", true),
        &["  Model:         Sample\n  Serial number: S1\n"],
    );
    let json = model::report_json(&sections, "today", false);
    let json: serde_json::Value = serde_json::from_str(&json).unwrap();
    let groups = &json["sections"][1]["groups"];
    assert_eq!(groups.as_array().unwrap().len(), 1);
    assert_eq!(groups[0]["values"][1]["value"], "ext4");
    assert!(model::report_json(&sections, "today", true).contains("S2"));
}

struct Test {
    app: App,
    take: Box<dyn Fn() -> String>,
    asked: mpsc::Receiver<Ask>,
    goes_on: bool,
}

impl Test {
    fn new() -> Self {
        let (out, take) = test_out();
        let (asks, asked) = mpsc::channel();
        let app = App::new(out, asks, Arc::default());
        let mut test = Self {
            app,
            take: Box::new(take),
            asked,
            goes_on: true,
        };
        test.app.open();
        test
    }

    /// With everything that there is
    fn full() -> Self {
        let mut test = Self::new();
        for (section, groups) in sample() {
            test.app.learn(News::Found(section, groups));
        }
        test.app.learn(News::Done);
        test.send("!resize 0 body width=860 height=600");
        test
    }

    fn send(&mut self, text: &str) -> String {
        self.goes_on &= self.app.commands(parse(text).unwrap());
        (self.take)()
    }
}

#[test]
fn the_window() {
    let mut t = Test::new();
    let out = t.send("");
    has_all(&out, &["+app-window w", "Gathering information…"]);
    assert!(matches!(t.asked.try_recv(), Ok(Ask::Everything)));
    t.app.learn(News::Found("overview", sample().remove(0).1));
    let out = t.send("");
    has_all(
        &out,
        &[
            "+source-item section-overview index=0",
            "+list-view rows-overview count=3",
            "+text picture-title content=Sample",
            "+list-item rows-overview-1 index=1",
        ],
    );
    assert!(!out.contains("section-storage"), "{out}");
    t.app.learn(News::Found("storage", sample().remove(1).1));
    t.app.learn(News::Done);
    let out = t.send("");
    assert!(!out.contains("+list-item rows-"), "only one is new: {out}");

    let out = t.send("!select 0 sections selected=1 current=1");
    has_all(
        &out,
        &[
            "-list-view rows-overview",
            "+list-view rows-storage count=5",
            "+progress-bar rows-storage-1-b value=0.500",
            "content=Storage",
        ],
    );
    // Values that change are asked for again, but only one at a time.
    assert_eq!(t.app.tick(Instant::now()), Duration::from_secs(3600));
    assert!(matches!(t.asked.try_recv(), Ok(Ask::Section("storage"))));
    t.app.tick(Instant::now());
    assert!(t.asked.try_recv().is_err());
    let mut groups = sample().remove(1).1;
    groups[0].rows[0].share = Some(0.75);
    t.app.learn(News::Found("storage", groups));
    let out = t.send("");
    has_all(&out, &["+progress-bar rows-storage-1-b value=0.750"]);
    assert!(!out.contains("+list-item rows-storage-2"), "{out}");
    assert!(t.app.tick(Instant::now()) <= PERIOD);
    t.send("!configure 0 w minimized");
    t.app.next = Some(Instant::now());
    t.app.tick(Instant::now());
    assert!(t.asked.try_recv().is_err(), "nobody sees it");

    let out = t.send("!keydown 0 body key=ArrowLeft mod-alt");
    has_all(&out, &["+list-view rows-overview"]);
    assert!(t.goes_on);
    t.send("!close 0 w");
    assert!(!t.goes_on);
}

#[test]
fn searching() {
    let mut t = Test::full();
    let out = t.send("!input 0 find value=form");
    has_all(
        &out,
        &[
            "+list-view rows-found count=2",
            "content=\"Storage › System\"",
            "content=\"1 result\"",
        ],
    );
    let out = t.send("!input 1 find value=serial");
    has_all(
        &out,
        &["content=\"2 results\"", ".reveal rows-found index=0"],
    );
    let out = t.send("!input 2 find value=zzz");
    has_all(&out, &["-list-view rows-found", "No results"]);
    t.send("!input 3 find value=serial");
    let out = t.send("!open 0 rows-found index=3 seat=c:s");
    has_all(
        &out,
        &[
            "+list-view rows-storage",
            ".select rows-storage selected=4",
            ".focus rows-storage seat=c:s",
            "+text-field find placeholder=Search purpose=search value=\"\"",
        ],
    );
    t.send("!input 4 find value=form");
    let out = t.send("!keydown 0 body key=Escape");
    has_all(&out, &["+list-view rows-storage"]);
}

#[test]
fn copying_and_saving() {
    let mut t = Test::full();
    t.send("!select 0 rows-overview selected=1 current=1");
    let out = t.send("!keydown 0 body key=c mod-ctrl seat=c:s ?paste 0 copied type=text/plain");
    has_all(&out, &["+clipboard copied seat=c:s", "text=Sample"]);
    let out = t.send("!activate 0 menu-copy-section ?paste 1 copied type=text/plain");
    has_all(&out, &["Serial number: S1"]);

    let folder = Folder::new("reports");
    let out = t.send("!press 0 do-save");
    has_all(&out, &["+file-dialog ask parent=w mode=save"]);
    let path = folder.0.join("a.txt");
    let out = t.send(&format!("!select 0 ask paths=\"{}\"", path.display()));
    has_all(&out, &["-file-dialog ask"]);
    let saved = std::fs::read_to_string(&path).unwrap();
    assert!(
        saved.contains("ext4") && !saved.contains("S1") && !saved.contains("S2"),
        "{saved}"
    );
    let out = t.send("!press 0 do-share seat=c:s");
    has_all(
        &out,
        &[
            "+share share parent=w text=",
            "ext4",
            "name=\"Device Info.txt\" seat=c:s",
        ],
    );
    assert!(!out.contains("S1") && !out.contains("S2"), "{out}");
    has_all(&t.send("!done 0 share"), &["-share share"]);
    t.send("!activate 1 menu-save-all");
    // It waits until everything is known again.
    t.send("!press 1 do-refresh");
    let path = folder.0.join("b.json");
    t.send(&format!("!select 1 ask-all paths=\"{}\"", path.display()));
    assert!(!path.exists());
    t.app.learn(News::Done);
    let saved = std::fs::read_to_string(&path).unwrap();
    assert!(saved.starts_with('{') && saved.contains("S1"), "{saved}");
    assert_eq!(std::fs::read_dir(&folder.0).unwrap().count(), 2);
    let missing = folder.0.join("missing/c.txt");
    let out = t.send(&format!("!select 2 ask paths=\"{}\"", missing.display()));
    has_all(&out, &["+notification not-saved"]);
}

#[test]
fn narrow_windows() {
    let mut t = Test::full();
    let out = t.send("!resize 1 body width=400 height=600");
    has_all(&out, &["@navigation-view split panes=sidebar"]);
    let out = t.send("!select 0 sections selected=0 current=0");
    has_all(
        &out,
        &["@navigation-view split panes=content", "+button do-back"],
    );
    let out = t.send("!press 0 do-back seat=c:s");
    has_all(
        &out,
        &["@navigation-view split panes=sidebar", ".focus sections"],
    );
}

#[test]
fn what_others_know() {
    let mut t = Test::full();
    let out = t.send(
        "+battery h:battery level=80 state=charging left=3600
         +audio-device h:sound1 name=Loud direction=output volume=0.4 chosen
         +network h:net1 kind=wifi name=Home state=connected strength=70 secure
         +network h:net2 kind=wifi name=Other state=available strength=30
         +bluetooth-device h:bt1 name=Near state=available
         +process orchestrator:panel +process orchestrator:notes not-responding",
    );
    has_all(
        &out,
        &["section-battery", "section-sound", "section-network"],
    );
    assert!(!out.contains("section-bluetooth"), "{out}");
    let sections: BTreeMap<_, _> = t.app.sections().into_iter().collect();
    has_all(
        &text(&sections["battery"]),
        &["Level: 80%\nStatus: Charging\nTime until full: 1 hour\n"],
    );
    has_all(
        &text(&sections["sound"]),
        &["[Loud]\nKind: Output\nIn use: Yes\nVolume: 40%\n"],
    );
    let network = text(&sections["network"]);
    assert!(network.contains("Name: Home") && !network.contains("Other"));
    has_all(
        &text(&sections["software"]),
        &["BYO/OS: Version", "notes: Not responding\npanel: Running\n"],
    );
    t.send("!resize 2 screen width=1512 height=982 scale=2");
    let sections: BTreeMap<_, _> = t.app.sections().into_iter().collect();
    has_all(
        &text(&sections["displays"]),
        &["Resolution: 3024 × 1964\nScaled to: 1512 × 982\nScale: 200%\n"],
    );
    // Programs only hear whole scales, but the compositor knows better.
    t.send(
        "+screen c:b name=Beamer width=1920 height=1080 scale=1 pixel-ratio=1 pixels='1920 1080'
         +screen c:a name=Built-in width=2016 height=1309 scale=1.5 pixel-ratio=2 pixels='3024 1964' main",
    );
    let sections: BTreeMap<_, _> = t.app.sections().into_iter().collect();
    let displays = text(&sections["displays"]);
    has_all(
        &displays,
        &[
            "[Built-in]\nResolution: 3024 × 1964\nScaled to: 2016 × 1309\nScale: 150%\n",
            "[Beamer]\nResolution: 1920 × 1080\nScaled to: 1920 × 1080\nScale: 100% (Recommended)\n",
        ],
    );
    assert!(displays.find("[Built-in]") < displays.find("[Beamer]"));
}

#[test]
fn displays_combine_inventory_and_live_scale_once_per_panel() {
    let mut t = Test::new();
    let panel = Group::new("Studio")
        .row("Resolution", "3008 × 1692".to_owned())
        .row("Scaled to", "1504 × 846 @ 60.00Hz".to_owned())
        .private("Serial number", "ABC".to_owned());
    t.app
        .learn(News::Found("displays", vec![panel.clone(), panel]));
    t.send("+screen c:a name=Studio width=1504 height=846 scale=2 pixels='3008 1692' main");
    let sections: BTreeMap<_, _> = t.app.sections().into_iter().collect();
    let displays = &sections["displays"];
    assert_eq!(displays.len(), 2);
    assert_eq!(displays[0].value("Scaled to"), Some("1504 × 846 @ 60.00Hz"));
    assert_eq!(displays[0].value("Scale"), Some("200% (Recommended)"));
    assert!(
        displays[0]
            .rows
            .iter()
            .any(|r| r.is_private && r.value == "ABC")
    );
    assert!(displays[1].value("Scale").is_none());
}

#[test]
fn tasks() {
    let mut t = Test::new();
    t.app.learn(News::At(0, 14));
    assert!(!t.send("").contains("+task"), "it may be over soon");
    t.app.loading.as_mut().unwrap().at_once();
    t.app.learn(News::At(1, 14));
    has_all(&t.send(""), &["+task loading", "done=1 total=14"]);
    t.app.learn(News::At(2, 14));
    has_all(&t.send(""), &["@task loading done=2"]);
    t.send("!cancel 0 loading");
    assert!(t.app.stop.load(Ordering::Relaxed));
    t.app.learn(News::Done);
    has_all(&t.send(""), &["-task loading"]);
    assert!(!t.app.stop.load(Ordering::Relaxed));
}
