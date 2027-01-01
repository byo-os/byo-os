//! Switches and sliders for what is in this computer.

use byo::Command;
use byo::Prop;
use byo::tree::ObjectTree;
use byo_kit::objects::{Object, is, text};
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::Page;
use byo_kit::plain;
use byo_kit::props::get;
use byo_kit::tr;
use byo_kit::widgets::{Answers, Ask, Draw, Press, Provider, Size, Timeline};

use crate::look;

/// Settings that the switches are for: the object, domain, key, and what it is without any
const SETTINGS: [(&str, &str, &str, &str); 2] = [
    ("quiet", "panel", "do-not-disturb", "false"),
    ("scheme", "look", "color-scheme", "dark"),
];

#[derive(Default)]
pub struct Controls {
    is_quiet: bool,
    is_light: bool,
}

/// Something that can be on or off
struct Toggle {
    action: &'static str,
    icon: &'static str,
    label: String,
    is_on: bool,
    /// What it has if it is on
    color: &'static str,
}

fn chosen<'a>(tree: &'a ObjectTree, direction: &str) -> Option<&'a Object> {
    let all = tree.objects_of_type("audio-device").into_iter();
    all.filter(|d| text(d, "direction") == direction)
        .find(|d| is(d, "chosen"))
}

fn radio<'a>(tree: &'a ObjectTree, kind: &str) -> Option<&'a Object> {
    let all = tree.objects_of_type("radio").into_iter();
    all.into_iter().find(|r| text(r, "kind") == kind)
}

fn network(tree: &ObjectTree) -> Option<&Object> {
    let all = tree.objects_of_type("network").into_iter();
    let connected = all.filter(|n| text(n, "state") == "connected");
    // A VPN is on top of another one.
    connected.min_by_key(|n| text(n, "kind") == "vpn")
}

fn number(object: &Object, name: &str) -> f64 {
    text(object, name).parse().unwrap_or(0.0)
}

impl Controls {
    fn toggles(&self, tree: &ObjectTree) -> Vec<Toggle> {
        let mut all = Vec::new();
        if let Some(radio) = radio(tree, "wifi") {
            let name = network(tree).filter(|n| text(n, "kind") == "wifi");
            all.push(Toggle {
                action: "wifi",
                icon: "sf:wifi fd:network-wireless",
                label: name.map_or("Wi-Fi".into(), |n| plain::line(text(n, "name"), 40)),
                is_on: is(radio, "on"),
                color: "from-[#5aa8ff] to-[#1f6ff0]",
            });
        }
        if let Some(radio) = radio(tree, "bluetooth") {
            all.push(Toggle {
                action: "bluetooth",
                icon: "sf:dot.radiowaves.left.and.right fd:bluetooth",
                label: tr!("Bluetooth").into(),
                is_on: is(radio, "on"),
                color: "from-[#5aa8ff] to-[#1f6ff0]",
            });
        }
        all.push(Toggle {
            action: "quiet",
            icon: "sf:moon.fill fd:notifications-disabled",
            label: tr!("Do Not Disturb").into(),
            is_on: self.is_quiet,
            color: "from-[#9a84ff] to-[#5b3fd9]",
        });
        all.push(Toggle {
            action: "dark",
            icon: "sf:circle.lefthalf.filled fd:weather-clear-night",
            label: tr!("Dark Mode").into(),
            is_on: !self.is_light,
            color: "from-[#6a7390] to-[#2c3247]",
        });
        if let Some(input) = chosen(tree, "input") {
            all.push(Toggle {
                action: "microphone",
                icon: "sf:mic.fill fd:audio-input-microphone",
                label: tr!("Microphone").into(),
                is_on: !is(input, "muted"),
                color: "from-[#ffb14a] to-[#f0761b]",
            });
        }
        if let Some(output) = chosen(tree, "output") {
            all.push(Toggle {
                action: "mute",
                icon: "sf:speaker.slash.fill fd:audio-volume-muted",
                label: tr!("Mute").into(),
                is_on: is(output, "muted"),
                color: "from-[#ff7a72] to-[#dd3a35]",
            });
        }
        all
    }

    fn switches(&self, ask: &Ask, tree: &ObjectTree) -> Timeline {
        let all = self.toggles(tree);
        let (count, columns) = match ask.size {
            Size::Medium => (6, 3),
            _ => (4, 2),
        };
        Timeline::new().at(ask.now, "p-3", |page| {
            page.view("all", "w-full h-full flex-col justify-between", |page| {
                for (row, toggles) in all[..all.len().min(count)].chunks(columns).enumerate() {
                    page.view(&format!("row-{row}"), "w-full flex-row justify-around", |page| {
                        for toggle in toggles {
                            let (is_on, name) = (toggle.is_on, toggle.action);
                            page.view(&format!("{name}-place"), "flex-1 min-w-0 flex-col items-center gap-1", |page| {
                                let color = match is_on {
                                    true => format!("bg-linear-to-b {} shadow-sm", toggle.color),
                                    false => "bg-fg/15".to_owned(),
                                };
                                let class = format!("w-10 h-10 rounded-full flex-row items-center justify-center transition-colors duration-150 {color}");
                                page.action(name, (name, if is_on { "off" } else { "on" }), &class, |page| {
                                    let class = if is_on { "text-white" } else { "text-fg" };
                                    page.symbol(&format!("{name}-icon"), toggle.icon, 20, class);
                                });
                                if !ask.is(Size::Small) {
                                    page.text(&format!("{name}-label"), &toggle.label, "max-w-full truncate text-center text-[10px] font-medium text-fg-muted");
                                }
                            });
                        }
                    });
                }
            });
        })
    }

    fn sound(ask: &Ask, tree: &ObjectTree) -> Timeline {
        let Some(output) = chosen(tree, "output") else {
            let icon = "sf:speaker.slash.fill fd:audio-volume-muted";
            return look::nothing(ask.now, icon, tr!("No sound output"), "");
        };
        let volume = if is(output, "muted") {
            0.0
        } else {
            number(output, "volume")
        };
        let name = plain::line(text(output, "name"), 60);
        let icon = match volume {
            v if v <= 0.0 => "sf:speaker.slash.fill fd:audio-volume-muted",
            v if v < 0.5 => "sf:speaker.wave.1.fill fd:audio-volume-low",
            _ => "sf:speaker.wave.3.fill fd:audio-volume-high",
        };
        let light = tree.objects_of_type("backlight").into_iter().next();
        let light = light
            .filter(|_| ask.is(Size::Medium))
            .map(|l| number(l, "level"));
        Timeline::new().at(ask.now, "", |page| {
            page.view(
                "all",
                "w-full h-full flex-col justify-center gap-1",
                |page| {
                    page.text(
                        "name",
                        &name,
                        "w-full truncate text-xs font-semibold text-fg",
                    );
                    level(page, "volume", icon, volume, tr!("Volume"));
                    if let Some(light) = light {
                        page.text(
                            "light-name",
                            tr!("Display"),
                            "w-full mt-3 truncate text-xs font-semibold text-fg",
                        );
                        level(
                            page,
                            "light",
                            "sf:sun.max.fill fd:brightness-high",
                            light,
                            tr!("Brightness"),
                        );
                    }
                },
            );
        })
    }

    fn network(ask: &Ask, tree: &ObjectTree) -> Timeline {
        let now = network(tree);
        let (icon, name, more) = match now {
            None => (
                "sf:wifi.slash fd:network-offline",
                tr!("Not Connected").to_owned(),
                String::new(),
            ),
            Some(n) => {
                let (icon, kind) = match text(n, "kind") {
                    "wifi" => ("sf:wifi fd:network-wireless", "Wi-Fi"),
                    "vpn" => ("sf:lock.shield.fill fd:network-vpn", "VPN"),
                    _ => ("sf:cable.connector fd:network-wired", tr!("Ethernet")),
                };
                let more = match text(n, "strength") {
                    "" => kind.to_owned(),
                    strength => format!("{kind} · {strength}%"),
                };
                (icon, plain::line(text(n, "name"), 60), more)
            }
        };
        let class = match now {
            Some(_) => "bg-linear-to-br from-[#3aa0ff] to-[#2456dd]",
            None => "bg-linear-to-br from-[#7d8698] to-[#4a5163]",
        };
        let words = |page: &mut Page| {
            page.view("words", "w-full min-w-0 flex-col", |page| {
                page.text(
                    "name",
                    &name,
                    "w-full truncate text-sm font-semibold text-white",
                );
                if !more.is_empty() {
                    page.text("more", &more, "w-full truncate text-xs text-white/80");
                }
            });
        };
        Timeline::new().at(ask.now, class, |page| match ask.size {
            Size::Mini => page.view(
                "all",
                "w-full h-full flex-row items-center gap-2.5",
                |page| {
                    page.symbol("icon", icon, 26, "text-white");
                    page.view("side", "flex-1 min-w-0 flex-col", words);
                },
            ),
            _ => page.view("all", "w-full h-full flex-col justify-between", |page| {
                page.symbol("icon", icon, 34, "text-white");
                words(page);
            }),
        })
    }
}

fn level(page: &mut Page, name: &str, icon: &str, value: f64, label: &str) {
    page.view(
        &format!("{name}-row"),
        "w-full flex-row items-center gap-2",
        |page| {
            page.symbol(&format!("{name}-icon"), icon, 18, "text-fg-muted");
            let props = [
                val("label", label),
                flag("plain"),
                val("min", "0"),
                val("max", "1"),
                val("step", "0.01"),
                val("value", format!("{value:.2}")),
                val("action", name),
                val("class", "flex-1"),
            ];
            page.put("slider", name, &props);
        },
    );
}

impl Provider for Controls {
    fn start(&mut self, out: &SharedOut) {
        out.page(|page| {
            page.put("widget-watcher", "watcher", &[]);
            for (id, domain, key, usual) in SETTINGS {
                let props = [
                    val("domain", domain),
                    val("key", key),
                    val("default", usual),
                ];
                page.put("setting", id, &props);
            }
        });
        out.batch(|em| em.observe_many(&["audio-device", "radio", "network", "backlight"]));
    }

    fn hear(&mut self, command: &Command, _: &SharedOut) -> bool {
        let Command::Event {
            kind, id, props, ..
        } = command
        else {
            return false;
        };
        let value = get(props, "value").unwrap_or_default();
        match (kind.as_str(), &**id) {
            ("change", "quiet") => self.is_quiet = value == "true",
            ("change", "scheme") => self.is_light = value == "light",
            _ => return false,
        }
        true
    }

    fn draw(&mut self, ask: &Ask, tree: &ObjectTree, _: &Answers) -> Timeline {
        match &*ask.kind {
            "sound" => Self::sound(ask, tree),
            "network" => Self::network(ask, tree),
            _ => self.switches(ask, tree),
        }
    }

    fn press(&mut self, _: &Ask, press: &Press, tree: &ObjectTree, out: &SharedOut) {
        let is_on = press.value == "on";
        let set = |object: Option<&Object>, prop: Prop| {
            if let Some(object) = object {
                out.batch(|em| em.message("set", &object.id, &[prop]));
            }
        };
        match &*press.action {
            "wifi" | "bluetooth" => set(radio(tree, &press.action), val("on", is_on.to_string())),
            "microphone" => set(chosen(tree, "input"), val("muted", (!is_on).to_string())),
            "mute" => set(chosen(tree, "output"), val("muted", is_on.to_string())),
            "volume" => set(chosen(tree, "output"), val("volume", &*press.value)),
            "light" => {
                let light = tree.objects_of_type("backlight").into_iter().next();
                set(light, val("level", &*press.value));
            }
            "quiet" => {
                self.is_quiet = is_on;
                out.batch(|em| em.message("set", "quiet", &[val("value", is_on.to_string())]));
            }
            "dark" => {
                self.is_light = !is_on;
                let value = if is_on { "dark" } else { "light" };
                out.batch(|em| em.message("set", "scheme", &[val("value", value)]));
            }
            _ => {}
        }
    }
}
