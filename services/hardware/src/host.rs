//! What macOS has, from the programs that come with it. All of it can be read without a password. What can't be changed from
//! outside, such as pairing or the time zone, is only shown, and `host-settings` opens the page of System Settings for it.
//!
//! macOS doesn't tell programs without the permission for locations what networks are called. They have no name then.

use byo::Prop;
use byo_kit::out::{clean, flag, val};
use byo_kit::tr;
use serde_json::Value;

use crate::Shown;
use crate::clock;
use crate::run::ask;

/// The pages of System Settings, by those of ours
const PAGES: [(&str, &str); 10] = [
    ("wifi", "com.apple.wifi-settings-extension"),
    ("network", "com.apple.Network-Settings.extension"),
    ("bluetooth", "com.apple.BluetoothSettings"),
    ("sound", "com.apple.Sound-Settings.extension"),
    ("power", "com.apple.Battery-Settings.extension"),
    ("clock", "com.apple.Date-Time-Settings.extension"),
    ("region", "com.apple.Localization-Settings.extension"),
    ("printers", "com.apple.Print-Scan-Settings.extension"),
    ("users", "com.apple.Users-Groups-Settings.extension"),
    ("storage", "com.apple.settings.Storage"),
];

/// A connection in the list of macOS
#[derive(Debug, PartialEq)]
struct Port {
    name: String,
    /// What it is called by itself, such as `Wi-Fi`
    kind: String,
    device: String,
}

/// `networksetup -listnetworkserviceorder` has two lines for each: `(1) Office LAN` and
/// `(Hardware Port: Ethernet, Device: en5)`. Those that are switched off have a star instead of the number.
fn read_ports(text: &str) -> Vec<Port> {
    let mut name = "";
    let mut all = Vec::new();
    for line in text.lines().map(str::trim) {
        if let Some(rest) = line.strip_prefix("(Hardware Port: ") {
            let parts = rest.trim_end_matches(')').split_once(", Device: ");
            if let Some((kind, device)) = parts.filter(|(_, device)| is_device(device)) {
                all.push(Port {
                    name: name.to_owned(),
                    kind: kind.to_owned(),
                    device: device.to_owned(),
                });
            }
        } else if let Some((number, rest)) = line.strip_prefix('(').and_then(|l| l.split_once(") "))
        {
            let is_on = number.parse::<u32>().is_ok();
            name = if is_on { rest } else { "" };
        }
    }
    all.retain(|p| !p.name.is_empty());
    all
}

fn is_device(name: &str) -> bool {
    (1..=15).contains(&name.len()) && name.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// The value in a line such as `Subnet mask: 255.255.255.0`, or `SSID : Home`
fn line_of<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    text.lines().find_map(|line| {
        let (key, value) = line.split_once(':')?;
        let value = value.trim();
        let is_it = key.trim() == name && !matches!(value, "" | "none" | "(null)" | "<redacted>");
        is_it.then_some(value)
    })
}

/// A port with what others say about it: `info` is from `networksetup -getinfo`, `state` from `ifconfig`, `summary` from
/// `ipconfig getsummary`, and `dns` from `scutil --dns`.
fn show_port(port: &Port, info: &str, state: &str, summary: &str, dns: &str) -> Shown {
    let is_wifi = port.kind == "Wi-Fi";
    let address = line_of(info, "IP address");
    let is_active = line_of(state, "status") == Some("active");
    let name = match is_wifi {
        true => line_of(summary, "SSID").unwrap_or(tr!("Wi-Fi network")),
        false => &port.name,
    };
    let mut props = vec![
        val("kind", if is_wifi { "wifi" } else { "wired" }),
        val("name", clean(name, 64)),
        val(
            "state",
            match (is_active, address) {
                (true, Some(_)) => "connected",
                (true, None) => "connecting",
                _ => "unplugged",
            },
        ),
        val("interface", &*port.device),
    ];
    let mut fact = |name: &str, value: Option<String>| {
        props.extend(value.map(|v| val(name, clean(&v, 300))));
    };
    let hardware = state.lines().find_map(|l| l.trim().strip_prefix("ether "));
    fact(
        "hardware-address",
        hardware.map(|h| h.trim().to_uppercase()),
    );
    if is_active {
        let mask = line_of(info, "Subnet mask").and_then(crate::profile::read_mask);
        let address = address.map(|a| match mask {
            Some(prefix) => format!("{a}/{prefix}"),
            None => a.to_owned(),
        });
        fact("address", address);
        fact("router", line_of(info, "Router").map(str::to_owned));
        let mut servers: Vec<&str> = Vec::new();
        // Only the first resolver is for everything.
        for line in dns
            .lines()
            .skip_while(|l| !l.starts_with("resolver #1"))
            .skip(1)
        {
            let line = line.trim();
            if line.starts_with("resolver") {
                break;
            }
            if line.starts_with("nameserver")
                && let Some((_, server)) = line.split_once(" : ")
            {
                servers.push(server.trim());
            }
        }
        fact("dns", (!servers.is_empty()).then(|| servers.join("\n")));
    }
    ("network", format!("mac-{}", port.device), props)
}

/// `scutil --nc list` has lines such as `* (Connected)  6F1A-… VPN (org.x) "Home" [VPN:org.x]`.
fn read_vpns(text: &str) -> Vec<Shown> {
    let one = |line: &str| {
        let (state, rest) = line.strip_prefix("* (")?.split_once(')')?;
        let id = rest.split_whitespace().next()?;
        let is_id = id.len() == 36 && id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-');
        let name = rest.split('"').nth(1)?;
        let props = vec![
            val("kind", "vpn"),
            val("name", clean(name, 64)),
            val(
                "state",
                match state {
                    "Connected" => "connected",
                    "Connecting" => "connecting",
                    _ => "available",
                },
            ),
            flag("saved"),
        ];
        is_id.then(|| ("network", format!("mac-vpn-{id}"), props))
    };
    text.lines().filter_map(one).collect()
}

/// `pmset -g batt` says ` -InternalBattery-0 (id=1)	85%; discharging; 5:12 remaining present: true`.
fn read_battery(text: &str) -> Option<Shown> {
    let line = text.lines().find(|l| l.contains("InternalBattery"))?;
    let (level, rest) = line.split_once('%')?;
    let level: u32 = level.rsplit(char::is_whitespace).next()?.parse().ok()?;
    let mut parts = rest.trim_start_matches(';').split(';').map(str::trim);
    let state = match parts.next()? {
        "charging" | "finishing charge" => "charging",
        "discharging" => "discharging",
        "charged" => "full",
        _ => "holding",
    };
    let time = parts.next().and_then(|p| p.split_whitespace().next());
    let left = time.and_then(|t| {
        let (hours, minutes) = t.split_once(':')?;
        Some(hours.parse::<u64>().ok()? * 3600 + minutes.parse::<u64>().ok()? * 60)
    });
    let left = left.filter(|l| *l > 0 && matches!(state, "charging" | "discharging"));
    let mut props = vec![
        val("level", level.min(100).to_string()),
        val("state", state),
    ];
    props.extend(left.map(|l| val("left", l.to_string())));
    Some(("battery", "battery".to_owned(), props))
}

/// `system_profiler -json SPBluetoothDataType`
fn read_bluetooth(text: &str) -> Vec<Shown> {
    let all: Value = serde_json::from_str(text).unwrap_or_default();
    let all = &all["SPBluetoothDataType"][0];
    let Some(state) = all["controller_properties"]["controller_state"].as_str() else {
        return Vec::new();
    };
    let mut radio = vec![
        val("kind", "bluetooth"),
        val("name", "Bluetooth"),
        flag("fixed"),
    ];
    radio.extend((state == "attrib_on").then(|| flag("on")));
    let mut shown = vec![("radio", "bluetooth".to_owned(), radio)];
    for (list, state) in [
        ("device_connected", "connected"),
        ("device_not_connected", "available"),
    ] {
        let devices = all[list].as_array().into_iter().flatten();
        for (name, device) in devices.filter_map(Value::as_object).flatten() {
            let of = |key: &str| device[key].as_str().unwrap_or_default();
            let address = of("device_address");
            let looks = match of("device_minorType") {
                "Headphones" | "Headset" => "audio-headphones",
                "Speaker" => "audio-speakers",
                "Mouse" => "input-mouse",
                "Keyboard" => "input-keyboard",
                "Gamepad" => "input-gaming",
                "Phone" | "MobilePhone" => "phone",
                _ => "",
            };
            let mut props = vec![
                val("name", clean(name, 100)),
                val("state", state),
                val("address", clean(address, 30)),
                flag("paired"),
                flag("fixed"),
            ];
            if !looks.is_empty() {
                props.push(val("looks", looks));
            }
            let levels = ["device_batteryLevelMain", "device_batteryLevelLeft"].map(of);
            let level = levels.into_iter().find(|l| !l.is_empty());
            let level = level.and_then(|l| l.trim_end_matches('%').parse::<u32>().ok());
            props.extend(level.map(|l| val("battery", l.min(100).to_string())));
            let id: String = address
                .chars()
                .filter(char::is_ascii_alphanumeric)
                .collect();
            if !id.is_empty() {
                shown.push(("bluetooth-device", format!("mac-blue-{id}"), props));
            }
        }
    }
    shown
}

/// The time zone, from where `/etc/localtime` leads to
fn zone_of(link: &str) -> Option<&str> {
    let (_, zone) = link.split_once("zoneinfo/")?;
    clock::is_zone(zone).then_some(zone)
}

/// Only administrators may ask whether it is set automatically.
fn show_clock(link: &str) -> Option<Shown> {
    let props: Vec<Prop> = vec![val("zone", zone_of(link)?)];
    Some(("system-clock", "clock".to_owned(), props))
}

/// Everything but Bluetooth, which takes longer
pub fn look() -> Vec<Shown> {
    let setup = "/usr/sbin/networksetup";
    let named = |name: &str| vec![val("name", name)];
    let mut all: Vec<Shown> = vec![
        (
            "host-settings",
            "host-settings".to_owned(),
            named(tr!("System Settings")),
        ),
        ("network-system", "networks".to_owned(), named("macOS")),
    ];
    let dns = ask("/usr/sbin/scutil", &["--dns"]).unwrap_or_default();
    let ports = ask(setup, &["-listnetworkserviceorder"]).unwrap_or_default();
    for port in read_ports(&ports) {
        // It isn't connected to the computer now, or it is a bridge of macOS itself.
        let state = ask("/sbin/ifconfig", &[&port.device]);
        let Some(state) = state.filter(|_| port.device.starts_with("en")) else {
            continue;
        };
        let info = ask(setup, &["-getinfo", &port.name]).unwrap_or_default();
        let mut summary = String::new();
        if port.kind == "Wi-Fi" {
            let power = ask(setup, &["-getairportpower", &port.device]).unwrap_or_default();
            let is_on = power.trim_end().ends_with(": On");
            let mut radio = vec![val("kind", "wifi"), val("name", tr!("Wi-Fi"))];
            radio.push(val("interface", &*port.device));
            radio.extend(is_on.then(|| flag("on")));
            all.push(("radio", "wifi".to_owned(), radio));
            summary = ask("/usr/sbin/ipconfig", &["getsummary", &port.device]).unwrap_or_default();
            // There is nothing in the list then.
            if line_of(&state, "status") != Some("active") {
                continue;
            }
        }
        all.push(show_port(&port, &info, &state, &summary, &dns));
    }
    all.extend(read_vpns(
        &ask("/usr/sbin/scutil", &["--nc", "list"]).unwrap_or_default(),
    ));
    all.extend(read_battery(
        &ask("/usr/bin/pmset", &["-g", "batt"]).unwrap_or_default(),
    ));
    let link = std::fs::read_link("/etc/localtime").unwrap_or_default();
    all.extend(show_clock(&link.to_string_lossy()));
    let locale = byo_kit::formats::system().locale.clone();
    if !locale.is_empty() {
        let props = vec![val("language", clean(&locale, 60))];
        all.push(("system-language", "language".to_owned(), props));
    }
    all
}

pub fn look_for_bluetooth() -> Vec<Shown> {
    let text = ask(
        "/usr/sbin/system_profiler",
        &["-json", "SPBluetoothDataType"],
    );
    read_bluetooth(&text.unwrap_or_default())
}

/// What to run for a message, as a program and its arguments
#[derive(Debug, PartialEq)]
pub struct Plan(&'static str, Vec<String>);

/// `wifi` is the device of the Wi-Fi. `None` if nothing can be done about it.
pub fn plan(kind: &str, target: &str, props: &[Prop], wifi: Option<&str>) -> Option<Plan> {
    let get = |name| byo_kit::props::get(props, name);
    match (kind, target) {
        ("set", "wifi") => {
            let state = if get("on")? == "true" { "on" } else { "off" };
            let arguments = ["-setairportpower", wifi?, state].map(str::to_owned);
            Some(Plan("/usr/sbin/networksetup", arguments.into()))
        }
        ("show", "host-settings") => {
            let (_, page) = PAGES.iter().find(|(name, _)| Some(*name) == get("page"))?;
            Some(Plan(
                "/usr/bin/open",
                vec![format!("x-apple.systempreferences:{page}")],
            ))
        }
        ("connect" | "disconnect", target) => {
            let id = target.strip_prefix("mac-vpn-")?;
            let what = if kind == "connect" { "start" } else { "stop" };
            let arguments = ["--nc", what, id].map(str::to_owned);
            Some(Plan("/usr/sbin/scutil", arguments.into()))
        }
        _ => None,
    }
}

impl Plan {
    /// Returns whether it worked.
    pub fn run(&self) -> bool {
        let arguments: Vec<&str> = self.1.iter().map(String::as_str).collect();
        let is_done = ask(self.0, &arguments).is_some();
        if !is_done {
            tracing::warn!("{} doesn't do that", self.0);
        }
        is_done
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use byo_kit::props::{get, has};

    const PORTS: &str = "An asterisk (*) denotes that a network service is disabled.\n\
        (1) Office LAN\n(Hardware Port: USB 10/100/1000 LAN, Device: en7)\n\n\
        (*) Old\n(Hardware Port: Ethernet, Device: en9)\n\n\
        (2) Wi-Fi\n(Hardware Port: Wi-Fi, Device: en0)\n\n\
        (3) Home VPN\n(Hardware Port: com.wireguard.macos, Device: )\n";

    #[test]
    fn ports() {
        let all = read_ports(PORTS);
        let names: Vec<_> = all.iter().map(|p| (&*p.name, &*p.device)).collect();
        assert_eq!(names, [("Office LAN", "en7"), ("Wi-Fi", "en0")]);
        let info = "DHCP Configuration\nIP address: 192.168.1.5\nSubnet mask: 255.255.255.0\n\
                    Router: 192.168.1.1\nClient ID: \nIPv6: Automatic\nIPv6 IP address: none\n";
        let state = "en0: flags=8863<UP> mtu 1500\n\tether aa:bb:cc:dd:ee:ff\n\tstatus: active\n";
        let dns = "DNS configuration\n\nresolver #1\n  nameserver[0] : 9.9.9.9\n  nameserver[1] : 1.1.1.1\n\
                   \nresolver #2\n  nameserver[0] : 10.0.0.1\n";
        let (_, id, props) = show_port(&all[1], info, state, "  SSID : <redacted>\n", dns);
        assert_eq!(id, "mac-en0");
        let is = |name: &str, value: &str| assert_eq!(get(&props, name), Some(value), "{name}");
        is("name", "Wi-Fi network");
        is("state", "connected");
        is("address", "192.168.1.5/24");
        is("router", "192.168.1.1");
        is("dns", "9.9.9.9\n1.1.1.1");
        is("hardware-address", "AA:BB:CC:DD:EE:FF");
        let (.., props) = show_port(&all[1], info, state, "  SSID : Home\n", dns);
        assert_eq!(get(&props, "name"), Some("Home"));
        let (.., props) = show_port(&all[0], "", "\tstatus: inactive\n", "", dns);
        assert_eq!(get(&props, "state"), Some("unplugged"));
        assert_eq!(get(&props, "dns"), None);
    }

    #[test]
    fn vpns() {
        let id = "6F1A2B3C-0000-1111-2222-333344445555";
        let text = format!(
            "Available network connection services in the current set (*=enabled):\n\
             * (Connected)      {id} VPN (com.wireguard.macos) \"Home VPN\" [VPN:com.wireguard.macos]\n\
             * (Disconnected)   -x VPN (a) \"Bad\" [VPN:a]\n"
        );
        let all = read_vpns(&text);
        assert_eq!(all.len(), 1);
        assert_eq!(get(&all[0].2, "name"), Some("Home VPN"));
        assert_eq!(get(&all[0].2, "state"), Some("connected"));
        let plan = plan("disconnect", &all[0].1, &[], None).unwrap();
        assert_eq!(plan.1, ["--nc", "stop", id]);
    }

    #[test]
    fn the_battery() {
        let read = |line: &str| {
            let text =
                format!("Now drawing from 'x'\n -InternalBattery-0 (id=1)\t{line} present: true\n");
            let (.., props) = read_battery(&text).unwrap();
            ["level", "state", "left"].map(|n| get(&props, n).unwrap_or_default().to_owned())
        };
        assert_eq!(
            read("85%; discharging; 5:12 remaining"),
            ["85", "discharging", "18720"]
        );
        assert_eq!(read("100%; charged; 0:00 remaining"), ["100", "full", ""]);
        assert_eq!(
            read("80%; AC attached; not charging"),
            ["80", "holding", ""]
        );
        assert_eq!(read("40%; charging; (no estimate)"), ["40", "charging", ""]);
        assert!(read_battery("Now drawing from 'AC Power'\n").is_none());
    }

    #[test]
    fn bluetooth() {
        let text = r#"{"SPBluetoothDataType": [{
            "controller_properties": {"controller_state": "attrib_on"},
            "device_connected": [{"Ana’s Mouse": {"device_address": "AA:BB", "device_minorType": "Mouse",
                "device_batteryLevelMain": "70%"}}],
            "device_not_connected": [{"Speaker": {"device_address": "CC:DD"}}]
        }]}"#;
        let all = read_bluetooth(text);
        assert_eq!(all.len(), 3);
        assert!(has(&all[0].2, "on"));
        assert_eq!(all[1].1, "mac-blue-AABB");
        assert_eq!(get(&all[1].2, "battery"), Some("70"));
        assert_eq!(get(&all[2].2, "state"), Some("available"));
        assert!(read_bluetooth("").is_empty() && read_bluetooth("[]").is_empty());
    }

    #[test]
    fn what_is_run() {
        let on = [val("on", "true")];
        let wifi = plan("set", "wifi", &on, Some("en0")).unwrap();
        assert_eq!(wifi.1, ["-setairportpower", "en0", "on"]);
        assert_eq!(plan("set", "wifi", &on, None), None);
        let page = plan("show", "host-settings", &[val("page", "clock")], None).unwrap();
        assert_eq!(
            page.1,
            ["x-apple.systempreferences:com.apple.Date-Time-Settings.extension"]
        );
        assert_eq!(
            plan("show", "host-settings", &[val("page", "/etc")], None),
            None
        );
        assert_eq!(
            zone_of("/var/db/timezone/zoneinfo/Europe/Lisbon"),
            Some("Europe/Lisbon")
        );
    }
}
