//! Networks, Bluetooth, sound and power, which `byo-hardware` has as objects.

use std::collections::HashMap;

use byo::tree::ObjectTree;
use byo::{Command, Prop};
use byo_kit::objects::{Object, is, text};
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::Page;
use byo_kit::props::{get, has};

use crate::{card, line, row};

pub const KINDS: [&str; 8] = [
    "radio",
    "network",
    "bluetooth-device",
    "audio-device",
    "audio-stream",
    "battery",
    "power-profile",
    "backlight",
];

#[derive(Default)]
pub struct Hardware {
    pub tree: ObjectTree,
    /// The network that wants a password, and what was typed
    asking: Option<(String, String)>,
    /// A field that should have the focus once it is there, and for whom
    pub focus: Option<(String, String)>,
    seat: String,
    /// What didn't work, by object
    errors: HashMap<String, String>,
    /// What `?connect` was for, by its number
    requests: HashMap<u64, String>,
    next: u64,
    /// Where someone has put a slider, and whether they have let go of it
    wanted: HashMap<String, (f64, bool)>,
}

fn local(object: &Object) -> &str {
    object.id.rsplit(':').next().unwrap_or(&object.id)
}

fn icon(id: &str, names: &str, page: &mut Page) {
    let props = [
        val("name", names),
        val("size", "24"),
        val("class", "flex-none"),
    ];
    page.put("icon", id, &props);
}

fn button(id: &str, label: &str, variant: &str, page: &mut Page) {
    let props = [
        val("label", label),
        val("size", "sm"),
        val("variant", variant),
    ];
    page.put("button", id, &props);
}

/// A row with a picture
fn thing(
    id: &str,
    names: &str,
    label: &str,
    note: &str,
    page: &mut Page,
    rest: impl FnOnce(&mut Page),
) {
    let class = "w-full flex flex-row items-center gap-3";
    page.view(&format!("{id}-thing"), class, |page| {
        icon(&format!("{id}-icon"), names, page);
        page.view(
            &format!("{id}-rest"),
            "flex-1 min-w-0 flex flex-col",
            |page| {
                row(id, label, note, page, rest);
            },
        );
    });
}

fn switch(id: &str, is_on: bool, page: &mut Page) {
    let props = [val("checked", is_on.to_string()), val("events", "change")];
    page.put("switch", id, &props);
}

fn slider(id: &str, level: f64, page: &mut Page) {
    let props = [
        val("min", "0"),
        val("max", "1"),
        val("step", "0.01"),
        val("value", level.to_string()),
        val("events", "input,change"),
        flag("plain"),
    ];
    let class = "w-[200px] shrink-0 flex flex-col";
    page.view(&format!("{id}-box"), class, |page| {
        page.put("slider", id, &props);
    });
}

fn select(id: &str, options: &[(String, String)], value: &str, page: &mut Page) {
    let options: Vec<_> = options
        .iter()
        .map(|(id, name)| format!("{id}={name}"))
        .collect();
    let props = [
        val("options", options.join("\n")),
        val("value", value),
        val("class", "w-[200px]"),
        val("events", "change"),
    ];
    page.put("select", id, &props);
}

/// What an `error` of `?connect` means
fn explain(error: &str) -> &'static str {
    match error {
        "password" => "The password isn't right",
        "not-supported" => "It wants a name and a certificate, which isn't possible here yet",
        "timeout" => "It didn't answer",
        "refused" => "It didn't want to be paired",
        _ => "That didn't work",
    }
}

fn describe_time(seconds: f64) -> String {
    let minutes = (seconds / 60.0).round() as u64;
    match (minutes / 60, minutes % 60) {
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m} min"),
    }
}

impl Hardware {
    /// One of our kinds has changed.
    pub fn update(&mut self, command: Command) {
        if let Command::Upsert { id, .. } = &command {
            self.wanted
                .retain(|w, (_, is_over)| w.as_str() != id.as_ref() || !*is_over);
        }
        self.tree.apply(&[command], str::to_owned, |_, _| ());
    }

    fn all(&self, kind: &str) -> Vec<&Object> {
        let mut all = self.tree.objects_of_type(kind);
        all.sort_by_key(|o| (text(o, "name").to_lowercase(), o.id.clone()));
        all
    }

    fn radio(&self, kind: &str) -> Option<&Object> {
        self.all("radio")
            .into_iter()
            .find(|r| text(r, "kind") == kind)
    }

    /// Whether there is anything to show on a page
    pub fn has(&self, page: &str) -> bool {
        match page {
            "network" => self.radio("wifi").is_some() || !self.all("network").is_empty(),
            "bluetooth" => self.radio("bluetooth").is_some(),
            "sound" => !self.all("audio-device").is_empty(),
            "power" => ["battery", "power-profile", "backlight"]
                .iter()
                .any(|k| !self.all(k).is_empty()),
            _ => true,
        }
    }

    /// Someone looks at a page now.
    pub fn enter(&mut self, page: &str, out: &SharedOut) {
        self.errors.clear();
        self.asking = None;
        let radio = match page {
            "network" => self.radio("wifi"),
            "bluetooth" => self.radio("bluetooth"),
            _ => None,
        };
        if let Some(id) = radio.map(|r| r.id.clone()) {
            out.batch(|em| em.message("scan", &id, &[] as &[Prop]));
        }
    }

    pub fn draw(&self, name: &str, page: &mut Page) {
        match name {
            "network" => self.draw_networks(page),
            "bluetooth" => self.draw_bluetooth(page),
            "sound" => self.draw_sound(page),
            _ => self.draw_power(page),
        }
    }

    fn note(&self, object: &Object, state: String) -> String {
        match self.errors.get(&object.id) {
            Some(error) => explain(error).to_owned(),
            None if self.requests.values().any(|r| *r == object.id) => "Connecting…".to_owned(),
            None => state,
        }
    }

    fn draw_networks(&self, page: &mut Page) {
        let networks = self.all("network");
        let of = |kind: &str| -> Vec<&Object> {
            let some = networks.iter().filter(|n| text(n, "kind") == kind);
            some.copied().collect()
        };
        if let Some(wifi) = self.radio("wifi") {
            let is_on = is(wifi, "on");
            let mut all = of("wifi");
            all.sort_by_key(|n| {
                let strength: i32 = text(n, "strength").parse().unwrap_or(0);
                (text(n, "state") == "available", !is(n, "saved"), -strength)
            });
            card("wifi", "Wi-Fi", page, |page| {
                let names = "sf:wifi fd:network-wireless";
                let note = match (is_on, all.is_empty()) {
                    (true, true) => "There is no network near",
                    _ => "",
                };
                thing("wifi-main", names, "Wi-Fi", note, page, |page| {
                    switch("radio-wifi", is_on, page);
                });
                for network in &all {
                    self.draw_network(network, page);
                }
            });
        }
        for (kind, title) in [("wired", "Cable"), ("vpn", "VPN")] {
            let all = of(kind);
            if !all.is_empty() {
                card(kind, title, page, |page| {
                    for network in all {
                        self.draw_network(network, page);
                    }
                });
            }
        }
    }

    fn draw_network(&self, network: &Object, page: &mut Page) {
        let id = local(network);
        let state = text(network, "state");
        line(&format!("{id}-line"), page);
        let note = match state {
            "connected" => "Connected",
            "connecting" => "Connecting…",
            _ if is(network, "saved") => "Known",
            _ if is(network, "secure") => "",
            _ => "Open: others can see what isn't encrypted",
        };
        let strength: f64 = text(network, "strength").parse().unwrap_or(100.0);
        let names = match text(network, "kind") {
            "wired" => "sf:cable.connector fd:network-wired",
            "vpn" => "sf:network.badge.shield.half.filled sf:lock.fill fd:network-vpn",
            _ if is(network, "secure") => "sf:wifi fd:network-wireless-encrypted",
            _ => "sf:wifi fd:network-wireless",
        };
        let label = text(network, "name");
        let note = self.note(network, note.to_owned());
        // Weak ones are fainter.
        let class = match strength {
            ..35.0 => "opacity-40",
            ..65.0 => "opacity-70",
            _ => "",
        };
        page.view(&format!("{id}-look"), "w-full flex flex-col", |page| {
            let class_of_row = "w-full flex flex-row items-center gap-3";
            page.view(&format!("{id}-thing"), class_of_row, |page| {
                page.view(
                    &format!("{id}-faint"),
                    &format!("flex-none {class}"),
                    |page| {
                        icon(&format!("{id}-icon"), names, page);
                    },
                );
                page.view(
                    &format!("{id}-rest"),
                    "flex-1 min-w-0 flex flex-col",
                    |page| {
                        row(id, label, &note, page, |page| match state {
                            "available" => {
                                if is(network, "saved") && text(network, "kind") == "wifi" {
                                    button(&format!("forget-{id}"), "Forget", "ghost", page);
                                }
                                button(&format!("connect-{id}"), "Connect", "default", page);
                            }
                            _ => button(&format!("disconnect-{id}"), "Disconnect", "default", page),
                        });
                    },
                );
            });
            let is_asked = self.asking.as_ref().is_some_and(|(a, _)| *a == network.id);
            if is_asked {
                let class = "w-full flex flex-row items-center gap-2 pb-3";
                page.view(&format!("{id}-ask"), class, |page| {
                    let props = [
                        val("placeholder", "Password"),
                        val("purpose", "password"),
                        val("class", "flex-1"),
                        val("events", "input,change"),
                        flag("autofocus"),
                    ];
                    page.put("text-field", &format!("password-{id}"), &props);
                    button(&format!("cancel-{id}"), "Cancel", "default", page);
                    button(&format!("join-{id}"), "Connect", "primary", page);
                });
            }
        });
    }

    fn draw_bluetooth(&self, page: &mut Page) {
        let Some(radio) = self.radio("bluetooth") else {
            return;
        };
        let is_on = is(radio, "on");
        card("blue", "Bluetooth", page, |page| {
            let names = "fd:bluetooth sf:wave.3.right";
            thing("blue-main", names, "Bluetooth", "", page, |page| {
                if is_on {
                    let label = match is(radio, "scanning") {
                        true => "Looking for devices…",
                        false => "Look for devices",
                    };
                    button("scan-bluetooth", label, "ghost", page);
                }
                switch("radio-bluetooth", is_on, page);
            });
        });
        let all = self.all("bluetooth-device");
        let (own, near): (Vec<_>, Vec<_>) = all.into_iter().partition(|d| is(d, "paired"));
        for (id, title, devices) in [("own", "My devices", own), ("near", "Near", near)] {
            if devices.is_empty() {
                continue;
            }
            card(&format!("blue-{id}"), title, page, |page| {
                for (i, device) in devices.iter().enumerate() {
                    if i > 0 {
                        line(&format!("{}-line", local(device)), page);
                    }
                    self.draw_device(device, page);
                }
            });
        }
    }

    fn draw_device(&self, device: &Object, page: &mut Page) {
        let id = local(device);
        let is_connected = text(device, "state") == "connected";
        let mut note = if is_connected { "Connected" } else { "" }.to_owned();
        if let Some(battery) = Some(text(device, "battery")).filter(|b| !b.is_empty()) {
            note += &format!(" · battery {battery} %");
        }
        let names = match text(device, "looks") {
            looks if looks.contains("headset") || looks.contains("headphone") => {
                "sf:headphones".to_owned()
            }
            "input-mouse" => "sf:computermouse.fill".to_owned(),
            "input-keyboard" => "sf:keyboard.fill".to_owned(),
            "phone" => "sf:iphone".to_owned(),
            "" => String::new(),
            looks => format!("fd:{looks}"),
        };
        let names = format!("{names} sf:wave.3.right");
        let note = self.note(device, note);
        thing(
            id,
            names.trim(),
            text(device, "name"),
            &note,
            page,
            |page| {
                if is(device, "paired") {
                    button(&format!("forget-{id}"), "Forget", "ghost", page);
                }
                let (what, label) = match is_connected {
                    true => ("disconnect", "Disconnect"),
                    false => ("connect", "Connect"),
                };
                button(&format!("{what}-{id}"), label, "default", page);
            },
        );
    }

    fn level(&self, object: &Object, name: &str) -> f64 {
        match self.wanted.get(&object.id) {
            Some((level, _)) => *level,
            None => text(object, name).parse().unwrap_or(0.0),
        }
    }

    fn draw_volume(&self, object: &Object, page: &mut Page) {
        let id = local(object);
        let is_muted = is(object, "muted");
        let level = self.level(object, "volume");
        let note = match is_muted {
            true => "Muted".to_owned(),
            false => format!("{:.0} %", level * 100.0),
        };
        let stream = text(object, "name");
        let is_stream = text(object, "direction").is_empty();
        let label = if is_stream { stream } else { "Volume" };
        row(&format!("{id}-volume"), label, &note, page, |page| {
            let label = if is_muted { "Unmute" } else { "Mute" };
            button(&format!("mute-{id}"), label, "ghost", page);
            slider(&format!("level-{id}"), level, page);
        });
    }

    fn draw_sound(&self, page: &mut Page) {
        let devices = self.all("audio-device");
        for (direction, title) in [("output", "Output"), ("input", "Input")] {
            let of: Vec<_> = devices
                .iter()
                .filter(|d| text(d, "direction") == direction)
                .collect();
            let Some(chosen) = of.iter().find(|d| is(d, "chosen")).or(of.first()) else {
                continue;
            };
            card(direction, title, page, |page| {
                row(&format!("{direction}-device"), "Device", "", page, |page| {
                    let names = of
                        .iter()
                        .map(|d| (d.id.clone(), text(d, "name").to_owned()));
                    let names: Vec<_> = names.collect();
                    select(&format!("choose-{direction}"), &names, &chosen.id, page);
                });
                line(&format!("{direction}-line"), page);
                self.draw_volume(chosen, page);
            });
        }
        let streams = self.all("audio-stream");
        if !streams.is_empty() {
            card("streams", "Apps", page, |page| {
                for (i, stream) in streams.iter().enumerate() {
                    if i > 0 {
                        line(&format!("{}-line", local(stream)), page);
                    }
                    self.draw_volume(stream, page);
                }
            });
        }
    }

    fn draw_power(&self, page: &mut Page) {
        let battery = self.all("battery").first().copied();
        let profile = self.all("power-profile").first().copied();
        if battery.is_some() || profile.is_some() {
            card("power", "Battery", page, |page| {
                if let Some(battery) = battery {
                    let left = text(battery, "left").parse().ok().map(describe_time);
                    let note = match (text(battery, "state"), left) {
                        ("charging", Some(left)) => format!("Charging, full in {left}"),
                        ("charging", None) => "Charging".to_owned(),
                        ("full", _) => "Full".to_owned(),
                        ("holding", _) => "Plugged in, but not charging".to_owned(),
                        (_, Some(left)) => format!("{left} left"),
                        (_, None) => "Not plugged in".to_owned(),
                    };
                    let level = format!("{} %", text(battery, "level"));
                    let names = "sf:battery.75 fd:battery";
                    thing("battery", names, &level, &note, page, |_| ());
                }
                if let Some(profile) = profile {
                    if battery.is_some() {
                        line("power-line", page);
                    }
                    let chosen = text(profile, "chosen");
                    let note = match chosen {
                        "power-saver" => "Slower, and lasts longer",
                        "performance" => "As fast as it can",
                        _ => "",
                    };
                    row("profile-r", "Speed", note, page, |page| {
                        let options = text(profile, "all").split_whitespace().map(|p| match p {
                            "power-saver" => "power-saver=Saving".to_owned(),
                            "balanced" => "balanced=Balanced".to_owned(),
                            "performance" => "performance=Fast".to_owned(),
                            other => format!("{other}={other}"),
                        });
                        let options: Vec<_> = options.collect();
                        let props = [
                            val("options", options.join("\n")),
                            val("value", chosen),
                            val("events", "change"),
                        ];
                        page.put("segmented", "choose-profile", &props);
                    });
                }
            });
        }
        if let Some(light) = self.all("backlight").first() {
            card("light", "Screen", page, |page| {
                let level = self.level(light, "level");
                let note = format!("{:.0} %", level * 100.0);
                let names = "sf:sun.max.fill fd:display-brightness";
                thing("bright", names, "Brightness", &note, page, |page| {
                    slider(&format!("level-{}", local(light)), level, page);
                });
            });
        }
    }

    fn find(&self, id: &str) -> Option<&Object> {
        let all = KINDS.iter().flat_map(|k| self.tree.objects_of_type(k));
        all.into_iter().find(|o| local(o) == id)
    }

    fn ask(&mut self, target: String) {
        let id = target.rsplit(':').next().unwrap_or(&target);
        self.focus = Some((format!("password-{id}"), self.seat.clone()));
        self.asking = Some((target, String::new()));
    }

    fn connect(&mut self, target: String, password: Option<&str>, out: &SharedOut) {
        self.errors.remove(&target);
        let number = self.next;
        self.next += 1;
        let props: Vec<Prop> = password.map(|p| val("password", p)).into_iter().collect();
        out.batch(|em| em.request("connect", number, &target, &props));
        self.requests.insert(number, target);
    }

    /// Requests are numbered here for all of Settings.
    pub fn launch(&mut self, app: String, props: &[Prop], out: &SharedOut) {
        out.batch(|em| em.request("launch", self.next, &app, props));
        self.next += 1;
    }

    /// `.connect`
    pub fn answer(&mut self, number: u64, props: &[Prop]) {
        let Some(target) = self.requests.remove(&number) else {
            return;
        };
        if let Some(error) = get(props, "error") {
            if error == "password" {
                self.ask(target.clone());
            }
            self.errors.insert(target, error.to_owned());
        }
    }

    /// Returns whether it was something of this.
    pub fn event(&mut self, kind: &str, id: &str, props: &[Prop], out: &SharedOut) -> bool {
        let Some((what, name)) = id.split_once('-') else {
            return false;
        };
        let value = get(props, "value").unwrap_or_default();
        let tell = |kind: &str, target: &str, props: &[Prop]| {
            out.batch(|em| em.message(kind, target, props));
        };
        match (kind, what, name) {
            ("change", "radio", radio) => {
                if let Some(radio) = self.radio(radio) {
                    let on = get(props, "checked").unwrap_or("false");
                    tell("set", &radio.id, &[val("on", on)]);
                }
                return true;
            }
            ("press", "scan", radio) => {
                if let Some(radio) = self.radio(radio) {
                    tell("scan", &radio.id, &[]);
                }
                return true;
            }
            ("change", "choose", "profile") => {
                if let Some(profile) = self.all("power-profile").first() {
                    tell("set", &profile.id, &[val("chosen", value)]);
                }
                return true;
            }
            ("change", "choose", _) => {
                tell("set", value, &[val("chosen", "true")]);
                return true;
            }
            _ => {}
        }
        let Some(object) = self.find(name) else {
            return false;
        };
        let target = object.id.clone();
        match (kind, what) {
            ("press", "connect") => {
                let needs_password =
                    is(object, "secure") && !is(object, "saved") && text(object, "kind") == "wifi";
                self.errors.remove(&target);
                if needs_password {
                    self.seat = get(props, "seat").unwrap_or_default().to_owned();
                    self.ask(target);
                } else {
                    self.connect(target, None, out);
                }
            }
            ("press", "disconnect" | "forget") => tell(what, &target, &[]),
            ("press", "cancel") => self.asking = None,
            ("input", "password") => self.asking = Some((target, value.to_owned())),
            ("press", "join") | ("change", "password") => {
                // It also comes if someone only goes somewhere else.
                if kind == "change" && !has(props, "entered") {
                    return true;
                }
                let typed = self
                    .asking
                    .take()
                    .map(|(_, typed)| typed)
                    .unwrap_or_default();
                let typed = if value.is_empty() { &typed } else { value };
                self.connect(target, Some(typed), out);
            }
            ("press", "mute") => {
                let muted = !is(object, "muted");
                tell("set", &target, &[val("muted", muted.to_string())]);
            }
            ("input" | "change", "level") => {
                let name = match object.kind.as_type() {
                    Some("backlight") => "level",
                    _ => "volume",
                };
                if let Ok(level) = value.parse::<f64>() {
                    tell("set", &target, &[val(name, value)]);
                    self.wanted.insert(target, (level, kind == "change"));
                }
            }
            _ => return false,
        }
        true
    }
}
