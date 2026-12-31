//! What other programs know: `byo-hardware` about sound, networks, Bluetooth and the battery, the
//! orchestrator about the programs that run, and the compositor about the screen.

use byo::tree::ObjectTree;
use byo_kit::objects::{Object, is, local, text};

use crate::model::{Group, duration, filled, percent};

pub const KINDS: [&str; 8] = [
    "radio",
    "network",
    "bluetooth-device",
    "audio-device",
    "battery",
    "power-profile",
    "process",
    "screen",
];

/// The screen that the window is on: its size as programs see it, and how many pixels one of these is
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Screen {
    pub width: f64,
    pub height: f64,
    pub scale: f64,
}

fn share(object: &Object, name: &str, most: f64) -> Option<f64> {
    let value: f64 = text(object, name).parse().ok()?;
    Some(value / most)
}

fn all<'a>(tree: &'a ObjectTree, kind: &str) -> Vec<&'a Object> {
    let mut all = tree.objects_of_type(kind);
    all.sort_by_key(|o| (text(o, "name").to_lowercase(), o.id.clone()));
    all
}

/// Add what these know about a section to what the computer has said.
pub fn complete(
    section: &str,
    tree: &ObjectTree,
    screen: Option<Screen>,
    found: &[Group],
) -> Vec<Group> {
    let mut groups = found.to_vec();
    match section {
        "displays" => {
            let mut own: Vec<Group> = screens(tree);
            if own.is_empty() {
                own.extend(screen.map(screen_group));
            } else {
                // The hardware inventory can describe the same panels as the
                // compositor. Consume matches one at a time for identical monitors.
                for display in &mut own {
                    let Some(at) = groups.iter().position(|item| {
                        item.title == display.title
                            && item.value("Resolution").is_some()
                            && item.value("Resolution") == display.value("Resolution")
                    }) else {
                        continue;
                    };
                    for row in groups.remove(at).rows {
                        match display.rows.iter_mut().find(|live| live.label == row.label) {
                            None => display.rows.push(row),
                            Some(live)
                                if row
                                    .value
                                    .strip_prefix(&live.value)
                                    .is_some_and(|extra| extra.starts_with(" @ ")) =>
                            {
                                *live = row
                            }
                            _ => {}
                        }
                    }
                }
            }
            groups.splice(0..0, own).for_each(drop);
        }
        "sound" => {
            let devices = all(tree, "audio-device").into_iter().map(sound);
            groups.splice(0..0, devices).for_each(drop);
        }
        "network" => {
            let networks = all(tree, "network").into_iter();
            let networks = networks.filter(|n| text(n, "state") == "connected");
            groups.splice(0..0, networks.map(network)).for_each(drop);
        }
        "bluetooth" => {
            let radios = all(tree, "radio").into_iter();
            let radios = radios.filter(|r| text(r, "kind") == "bluetooth");
            let radios = radios.map(|r| {
                let state = if is(r, "on") { "On" } else { "Off" };
                Group::new("Bluetooth").row("Status", state.to_owned())
            });
            let mut own: Vec<Group> = radios.collect();
            let devices = all(tree, "bluetooth-device").into_iter();
            // Others that are near aren't a part of this computer.
            let devices = devices.filter(|d| is(d, "paired") || text(d, "state") == "connected");
            own.extend(devices.map(bluetooth));
            groups.splice(0..0, own).for_each(drop);
        }
        "battery" => battery(tree, &mut groups),
        "software" => {
            let own = Group::new("Desktop")
                .row("BYO/OS", format!("Version {}", env!("CARGO_PKG_VERSION")));
            groups.insert(0, own);
            groups.push(programs(tree));
        }
        _ => {}
    }
    filled(groups)
}

/// What the compositor says about each, the main one first. The scale is the whole one, as in the settings.
fn screens(tree: &ObjectTree) -> Vec<Group> {
    // Nobody sees the others here.
    let mut all = all(tree, "screen");
    all.retain(|s| text(s, "of").is_empty());
    all.sort_by_key(|s| !is(s, "main"));
    let group = |screen: &Object| {
        let number = |name| text(screen, name).parse::<f64>().ok().filter(|n| *n > 0.0);
        let size = |width: f64, height: f64| format!("{width:.0} × {height:.0}");
        let pixels = text(screen, "pixels").split_once(' ');
        let pixels = pixels.map(|(width, height)| format!("{width} × {height}"));
        let scale = number("scale").map(|scale| {
            let own = number("pixel-ratio").unwrap_or(scale);
            match (scale - own).abs() < 0.001 {
                true => format!("{} (Recommended)", percent(scale)),
                false => percent(scale),
            }
        });
        let looks = number("width").zip(number("height"));
        let name = match text(screen, "name") {
            "" => "Display",
            name => name,
        };
        Group::new(name)
            .row("Resolution", pixels)
            .row(
                "Scaled to",
                looks.map(|(width, height)| size(width, height)),
            )
            .row("Scale", scale)
    };
    all.into_iter().map(group).collect()
}

fn screen_group(screen: Screen) -> Group {
    let pixels = |side: f64| (side * screen.scale).round();
    let size = |width: f64, height: f64| format!("{width:.0} × {height:.0}");
    let real = size(pixels(screen.width), pixels(screen.height));
    Group::new("Desktop")
        .row("Resolution", real)
        .row("Scaled to", size(screen.width, screen.height))
        .row("Scale", percent(screen.scale))
}

fn sound(device: &Object) -> Group {
    let is_input = text(device, "direction") == "input";
    let volume = share(device, "volume", 1.0);
    let shown = match is(device, "muted") {
        true => Some("Muted".to_owned()),
        false => volume.map(percent),
    };
    Group::new(text(device, "name"))
        .row("Kind", if is_input { "Input" } else { "Output" }.to_owned())
        .row("In use", is(device, "chosen").then(|| "Yes".to_owned()))
        .bar("Volume", shown, volume)
}

fn network(network: &Object) -> Group {
    let kind = match text(network, "kind") {
        "wifi" => "Wi-Fi",
        "wired" => "Ethernet",
        "vpn" => "VPN",
        other => other,
    };
    let strength = share(network, "strength", 100.0);
    Group::new(format!("{kind} connection"))
        .private("Name", text(network, "name").to_owned())
        .bar("Signal strength", strength.map(percent), strength)
        .row("Encrypted", is(network, "secure").then(|| "Yes".to_owned()))
}

fn bluetooth(device: &Object) -> Group {
    let is_connected = text(device, "state") == "connected";
    let state = if is_connected {
        "Connected"
    } else {
        "Not connected"
    };
    let battery = share(device, "battery", 100.0);
    Group::new(text(device, "name"))
        .row("Status", state.to_owned())
        .bar("Battery", battery.map(percent), battery)
}

fn battery(tree: &ObjectTree, groups: &mut Vec<Group>) {
    let is_known = groups.iter().any(|g| g.value("Level").is_some());
    let mut group = Group::new("Current status");
    if let Some(battery) = all(tree, "battery").first() {
        let (level, state) = (share(battery, "level", 100.0), text(battery, "state"));
        // The computer has said the same already.
        if !is_known {
            let state = match state {
                "charging" => "Charging",
                "discharging" => "Discharging",
                "full" => "Full",
                "holding" => "Plugged in, not charging",
                other => other,
            };
            group = group
                .bar("Level", level.map(percent), level)
                .row("Status", state.to_owned());
        }
        let label = match state {
            "charging" => "Time until full",
            _ => "Time remaining",
        };
        let left = text(battery, "left").parse::<f64>().ok();
        let left = left.filter(|l| *l > 0.0).map(|l| duration(l as u64));
        group = group.row(label, left);
    }
    if group.rows.is_empty() && !is_known {
        return;
    }
    if let Some(profile) = all(tree, "power-profile").first() {
        let name = match text(profile, "chosen") {
            "power-saver" => "Low Power",
            "balanced" => "Balanced",
            "performance" => "High Performance",
            other => other,
        };
        group = group.row("Power profile", name.to_owned());
    }
    groups.insert(0, group);
}

fn programs(tree: &ObjectTree) -> Group {
    let programs = all(tree, "process").into_iter();
    programs.fold(Group::new("Desktop components"), |group, program| {
        let name = local(&program.id);
        let state = match is(program, "not-responding") {
            true => "Not responding",
            false => "Running",
        };
        group.row(name, state.to_owned())
    })
}
