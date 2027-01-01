//! What other programs know: `byo-hardware` about sound, networks, Bluetooth and the battery, the
//! orchestrator about the programs that run, and the compositor about the screen.

use byo::tree::ObjectTree;
use byo_kit::objects::{Object, is, local, text};
use byo_kit::{tr, tr_later, trc};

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
                let state = if is(r, "on") { tr!("On") } else { tr!("Off") };
                Group::new(tr_later!("Bluetooth")).row(tr_later!("Status"), state.to_owned())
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
            let own = Group::new(tr_later!("Desktop")).row(
                tr_later!("BYO/OS"),
                tr!("Version {number}", number = env!("CARGO_PKG_VERSION")),
            );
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
                true => tr!("{percent} (Recommended)", percent = percent(scale)),
                false => percent(scale),
            }
        });
        let looks = number("width").zip(number("height"));
        let name = match text(screen, "name") {
            "" => tr!("Display").to_owned(),
            name => name.to_owned(),
        };
        Group::new(name)
            .row(tr_later!("Resolution"), pixels)
            .row(
                // Translators: A label before the size that everything looks like, such as 1440 × 900
                tr_later!("Scaled to"),
                looks.map(|(width, height)| size(width, height)),
            )
            .row(tr_later!("Scale"), scale)
    };
    all.into_iter().map(group).collect()
}

fn screen_group(screen: Screen) -> Group {
    let pixels = |side: f64| (side * screen.scale).round();
    let size = |width: f64, height: f64| format!("{width:.0} × {height:.0}");
    let real = size(pixels(screen.width), pixels(screen.height));
    Group::new(tr_later!("Desktop"))
        .row(tr_later!("Resolution"), real)
        .row(tr_later!("Scaled to"), size(screen.width, screen.height))
        .row(tr_later!("Scale"), percent(screen.scale))
}

fn sound(device: &Object) -> Group {
    let is_input = text(device, "direction") == "input";
    let volume = share(device, "volume", 1.0);
    let shown = match is(device, "muted") {
        true => Some(tr!("Muted").to_owned()),
        false => volume.map(percent),
    };
    Group::new(text(device, "name").to_owned())
        .row(
            tr_later!("Kind"),
            if is_input {
                // Translators: For sound, such as a microphone
                tr!("Input")
            } else {
                tr!("Output")
            }
            .to_owned(),
        )
        .row(
            // Translators: Whether this device plays or records the sound: “In use: Yes”
            tr_later!("In use"),
            is(device, "chosen").then(|| tr!("Yes").to_owned()),
        )
        .bar(tr_later!("Volume"), shown, volume)
}

fn network(network: &Object) -> Group {
    let title = match text(network, "kind") {
        "wifi" => tr!("Wi-Fi connection").to_owned(),
        "wired" => tr!("Ethernet connection").to_owned(),
        "vpn" => tr!("VPN connection").to_owned(),
        other => tr!("{name} connection", name = other),
    };
    let strength = share(network, "strength", 100.0);
    Group::new(title)
        .private(tr_later!("Name"), text(network, "name").to_owned())
        .bar(
            tr_later!("Signal strength"),
            strength.map(percent),
            strength,
        )
        .row(
            tr_later!("Encrypted"),
            is(network, "secure").then(|| tr!("Yes").to_owned()),
        )
}

fn bluetooth(device: &Object) -> Group {
    let is_connected = text(device, "state") == "connected";
    let state = if is_connected {
        tr!("Connected")
    } else {
        tr!("Not connected")
    };
    let battery = share(device, "battery", 100.0);
    Group::new(text(device, "name").to_owned())
        .row(tr_later!("Status"), state.to_owned())
        .bar(tr_later!("Battery"), battery.map(percent), battery)
}

fn battery(tree: &ObjectTree, groups: &mut Vec<Group>) {
    let is_known = groups.iter().any(|g| g.value("Level").is_some());
    let mut group = Group::new(tr_later!("Current status"));
    if let Some(battery) = all(tree, "battery").first() {
        let (level, state) = (share(battery, "level", 100.0), text(battery, "state"));
        // The computer has said the same already.
        if !is_known {
            let state = match state {
                "charging" => tr!("Charging"),
                "discharging" => tr!("Discharging"),
                "full" => tr!("Full"),
                "holding" => tr!("Plugged in, not charging"),
                other => other,
            };
            group = group
                // Translators: How full a battery is
                .bar(tr_later!("Level"), level.map(percent), level)
                .row(tr_later!("Status"), state.to_owned());
        }
        let label = match state {
            "charging" => tr_later!("Time until full"),
            _ => tr_later!("Time remaining"),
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
            "power-saver" => trc!("power", "Low Power"),
            "balanced" => trc!("power", "Balanced"),
            "performance" => trc!("power", "High Performance"),
            other => other,
        };
        group = group.row(tr_later!("Power profile"), name.to_owned());
    }
    groups.insert(0, group);
}

fn programs(tree: &ObjectTree) -> Group {
    let programs = all(tree, "process").into_iter();
    programs.fold(
        Group::new(tr_later!("Desktop components")),
        |group, program| {
            let name = local(&program.id);
            let state = match is(program, "not-responding") {
                true => tr!("Not responding"),
                // Translators: The state of a program
                false => tr!("Running"),
            };
            group.row(name.to_owned(), state.to_owned())
        },
    )
}
