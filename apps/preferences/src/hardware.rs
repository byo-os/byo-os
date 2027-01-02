//! Networks, Bluetooth, sound and power, which `byo-hardware` has as objects.

use std::collections::HashMap;

use byo::tree::ObjectTree;
use byo::{Command, Prop};
use byo_kit::formats;
use byo_kit::objects::{Object, is, text};
use byo_kit::out::{SharedOut, options, val};
use byo_kit::page::Page;
use byo_kit::props::{get, has};
use byo_kit::{tr, trc};

use crate::parts::{button, card, row, row_with_icon, select, switch};
use crate::sheet::{Ask, Sheet};

pub const KINDS: [&str; 18] = [
    "radio",
    "network",
    "bluetooth-device",
    "audio-device",
    "audio-stream",
    "battery",
    "power-profile",
    "backlight",
    "audio-system",
    "network-system",
    "system-clock",
    "system-language",
    "print-system",
    "printer",
    "print-job",
    "user-account",
    "storage",
    // Only on macOS, which has pages for what can't be changed here
    "host-settings",
];

#[derive(Default)]
pub struct Hardware {
    pub tree: ObjectTree,
    /// Pages of help can be opened.
    pub has_help: bool,
    /// The page that someone looks at
    page: String,
    /// The network that wants a password, and what was typed
    pub asking: Option<(String, String)>,
    /// A field that should have the focus once it is there, and for whom
    pub focus: Option<(String, String)>,
    pub seat: String,
    /// What didn't work, by object
    pub errors: HashMap<String, String>,
    /// What `?connect` was for, by its number
    requests: HashMap<u64, String>,
    next: u64,
    /// Where someone has put a slider, and whether they have let go of it
    wanted: HashMap<String, (f64, bool)>,
    /// Details of one network and so on, and what its requests were for
    pub sheet: Sheet,
    pub asks: HashMap<u64, Ask>,
    /// Someone looks at how loud the microphone is.
    is_listening: bool,
    /// Also the networks that are too far away
    pub has_all: bool,
    pub query: String,
}

pub fn local(object: &Object) -> &str {
    object.id.rsplit(':').next().unwrap_or(&object.id)
}

fn slider(id: &str, level: f64, page: &mut Page) {
    crate::parts::slider(id, (0.0, 1.0, 0.01), level, page);
}

/// What an `error` of `?connect` means
pub fn explain(error: &str) -> &'static str {
    match error {
        "password" => tr!("Incorrect password"),
        "not-supported" => tr!("This type of security isn’t supported"),
        "timeout" => tr!("Not responding"),
        "refused" => tr!("Pairing was declined"),
        _ => tr!("Couldn’t connect"),
    }
}

fn describe_time(seconds: f64) -> String {
    let minutes = (seconds / 60.0).round() as u64;
    match (minutes / 60, minutes % 60) {
        // Translators: A short time in minutes
        (0, minutes) => tr!("{minutes} min", minutes),
        // Translators: A time in hours
        (hours, 0) => tr!("{hours} h", hours),
        // Translators: A time in hours and minutes
        (hours, minutes) => tr!("{hours} h {minutes} min", hours, minutes),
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

    pub fn all(&self, kind: &str) -> Vec<&Object> {
        let mut all = self.tree.objects_of_type(kind);
        all.sort_by_key(|o| (text(o, "name").to_lowercase(), o.id.clone()));
        all
    }

    pub fn radio(&self, kind: &str) -> Option<&Object> {
        self.all("radio")
            .into_iter()
            .find(|r| text(r, "kind") == kind)
    }

    pub fn first(&self, kind: &str) -> Option<&Object> {
        self.all(kind).into_iter().next()
    }

    /// Whether there is anything to show on a page
    pub fn has(&self, page: &str) -> bool {
        match page {
            "wifi" => self.radio("wifi").is_some(),
            "network" => {
                let networks = self.all("network");
                self.first("network-system").is_some()
                    || networks.iter().any(|n| text(n, "kind") != "wifi")
            }
            "printers" => self.first("print-system").is_some(),
            "users" => self.first("user-account").is_some(),
            "storage" => self.first("storage").is_some(),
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
        page.clone_into(&mut self.page);
        self.errors.clear();
        self.asking = None;
        self.has_all = false;
        self.query.clear();
        // Some are only looked at from time to time.
        let object = match page {
            "wifi" => self.radio("wifi"),
            "bluetooth" => self.radio("bluetooth"),
            "printers" => self.first("print-system"),
            "users" => self.first("user-account"),
            "storage" => self.first("storage"),
            _ => None,
        };
        if let Some(id) = object.map(|r| r.id.clone()) {
            out.batch(|em| em.message("scan", &id, &[] as &[Prop]));
        }
        if page == "sound" && !self.is_listening {
            self.listen(out);
        }
    }

    /// The window is gone.
    pub fn leave(&mut self, out: &SharedOut) {
        self.page.clear();
        let mut page = Page::new(());
        self.close_sheet(&mut page);
        page.send(out);
    }

    /// Ask how loud the microphone is, as long as someone looks at that.
    fn listen(&mut self, out: &SharedOut) {
        let can = self.first("audio-system").is_some_and(|s| is(s, "levels"));
        let input = match can && self.page == "sound" {
            true => self.chosen("input").map(|d| d.id.clone()),
            false => None,
        };
        self.is_listening = input.is_some();
        if let Some(input) = input {
            let number = self.number();
            out.batch(|em| em.request("level", number, &input, &[] as &[Prop]));
        }
    }

    /// `.level`. The next question comes a moment later.
    pub fn hear_level(&mut self, props: &[Prop], out: &SharedOut) {
        let peak = get(props, "peak").and_then(|p| p.parse::<f64>().ok());
        let Some(peak) = peak.filter(|_| self.page == "sound") else {
            self.is_listening = false;
            return;
        };
        // Ears hear it like this, more or less.
        let value = format!("{:.2}", peak.clamp(0.0, 1.0).sqrt());
        out.batch(|em| {
            em.patch("progress-bar", "input-level", &[val("value", value)])?;
            em.upsert("timer", "level-time", &[val("delay", "80")])
        });
    }

    /// The device that is used for a direction
    fn chosen(&self, direction: &str) -> Option<&Object> {
        let mut all = self.all("audio-device");
        all.retain(|d| text(d, "direction") == direction);
        let chosen = all.iter().find(|d| is(d, "chosen")).copied();
        chosen.or(all.first().copied())
    }

    /// The number of the next request
    pub fn number(&mut self) -> u64 {
        self.next += 1;
        self.next - 1
    }

    pub fn draw(&self, name: &str, page: &mut Page) {
        match name {
            "wifi" => self.draw_wifi(page),
            "network" => self.draw_networks(page),
            "bluetooth" => self.draw_bluetooth(page),
            "sound" => self.draw_sound(page),
            "printers" => self.draw_printers(page),
            "users" => self.draw_users(page),
            "storage" => self.draw_storage(page),
            _ => self.draw_power(page),
        }
        self.draw_host(name, page);
    }

    /// Whether an answer about it hasn't come yet
    pub fn waits_for(&self, object: &Object) -> bool {
        self.requests.values().any(|r| *r == object.id)
    }

    pub fn note(&self, object: &Object, state: String) -> String {
        match self.errors.get(&object.id) {
            Some(error) => explain(error).to_owned(),
            None if self.waits_for(object) => tr!("Connecting…").to_owned(),
            None => state,
        }
    }

    fn draw_bluetooth(&self, page: &mut Page) {
        let Some(radio) = self.radio("bluetooth") else {
            return;
        };
        let is_on = is(radio, "on");
        card("blue", "", page, |page| {
            let names = "fd:bluetooth sf:wave.3.right";
            row_with_icon("blue-main", names, tr!("Bluetooth"), "", page, |page| {
                if is_on && !is(radio, "fixed") {
                    match is(radio, "scanning") {
                        true => page.busy("blue-scans", tr!("Searching…"), "text-xs text-fg-muted"),
                        false => {
                            button("scan-bluetooth", tr!("Search for Devices"), "default", page)
                        }
                    }
                }
                if !is(radio, "fixed") {
                    switch("radio-bluetooth", is_on, page);
                }
            });
        });
        let all = self.all("bluetooth-device");
        let (mut own, near): (Vec<_>, Vec<_>) = all.into_iter().partition(|d| is(d, "paired"));
        own.sort_by_key(|d| text(d, "state") != "connected");
        for (id, title, devices) in [
            ("own", tr!("My devices"), own),
            ("near", tr!("Nearby devices"), near),
        ] {
            if devices.is_empty() {
                continue;
            }
            card(&format!("blue-{id}"), title, page, |page| {
                for device in devices {
                    self.draw_device(device, page);
                }
            });
        }
    }

    fn draw_device(&self, device: &Object, page: &mut Page) {
        let id = local(device);
        let is_connected = text(device, "state") == "connected";
        let mut note = if is_connected { tr!("Connected") } else { "" }.to_owned();
        if let Ok(battery) = text(device, "battery").parse::<f64>() {
            let level = formats::percent(battery / 100.0);
            note += " · ";
            note += &tr!("Battery {level}", level);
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
        row_with_icon(
            id,
            names.trim(),
            text(device, "name"),
            &note,
            page,
            |page| {
                if is(device, "fixed") {
                    return;
                }
                if is(device, "paired") {
                    button(&format!("details-{id}"), tr!("Details…"), "default", page);
                }
                let (what, label) = match is_connected {
                    true => ("disconnect", tr!("Disconnect")),
                    false => ("connect", tr!("Connect")),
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
            true => tr!("Muted").to_owned(),
            false => formats::percent(level),
        };
        let stream = text(object, "name");
        let is_stream = object.kind.as_type() == Some("audio-stream");
        let label = if is_stream { stream } else { tr!("Volume") };
        row(&format!("{id}-volume"), label, &note, page, |page| {
            let label = if is_muted { tr!("Unmute") } else { tr!("Mute") };
            button(&format!("mute-{id}"), label, "default", page);
            slider(&format!("level-{id}"), level, page);
        });
    }

    fn draw_sound(&self, page: &mut Page) {
        let devices = self.all("audio-device");
        // Translators: For sound, such as a microphone
        for (direction, title) in [("output", tr!("Output")), ("input", tr!("Input"))] {
            let Some(chosen) = self.chosen(direction) else {
                continue;
            };
            let of = devices.iter().filter(|d| text(d, "direction") == direction);
            card(direction, title, page, |page| {
                row(
                    &format!("{direction}-device"),
                    tr!("Device"),
                    "",
                    page,
                    |page| {
                        let names = of.map(|d| format!("{}={}", d.id, text(d, "name")));
                        let names = names.collect::<Vec<_>>().join("\n");
                        select(&format!("choose-{direction}"), &names, &chosen.id, page);
                    },
                );
                self.draw_volume(chosen, page);
                let has_levels = self.first("audio-system").is_some_and(|s| is(s, "levels"));
                if direction == "input" && has_levels {
                    row("input-meter", tr!("Input level"), "", page, |page| {
                        let props = [val("value", "0"), val("class", "w-[110px] @md:w-[180px]")];
                        page.put("progress-bar", "input-level", &props);
                    });
                }
            });
        }
        card("mixer", "", page, |page| {
            row(
                "mixer-r",
                tr!("Volume and connections of apps"),
                "",
                page,
                |page| {
                    button("launch-mixer", tr!("Open Audio Mixer"), "default", page);
                },
            );
        });
        let mut streams = self.all("audio-stream");
        // Audio Mixer shows those that record, too. Nothing can be done with fixed ones.
        streams.retain(|s| text(s, "direction") != "input" && !is(s, "fixed"));
        if !streams.is_empty() {
            card("streams", tr!("Apps"), page, |page| {
                for stream in streams {
                    self.draw_volume(stream, page);
                }
            });
        }
    }

    pub fn has_battery(&self) -> bool {
        !self.all("battery").is_empty()
    }

    fn draw_power(&self, page: &mut Page) {
        let battery = self.all("battery").first().copied();
        let profile = self.all("power-profile").first().copied();
        if battery.is_some() || profile.is_some() {
            card("power", tr!("Battery"), page, |page| {
                if let Some(battery) = battery {
                    let left = text(battery, "left").parse().ok().map(describe_time);
                    let note = match (text(battery, "state"), left) {
                        ("charging", Some(left)) => tr!("Charging, {time} until full", time = left),
                        ("charging", None) => tr!("Charging").to_owned(),
                        ("full", _) => tr!("Fully charged").to_owned(),
                        ("holding", _) => tr!("Plugged in, not charging").to_owned(),
                        (_, Some(left)) => tr!("{time} remaining", time = left),
                        (_, None) => tr!("On battery power").to_owned(),
                    };
                    let level = text(battery, "level").parse().unwrap_or(0.0);
                    let level = formats::percent(level / 100.0);
                    let names = "sf:battery.75 fd:battery";
                    row_with_icon("battery", names, &level, &note, page, |_| ());
                }
                if let Some(profile) = profile {
                    let chosen = text(profile, "chosen");
                    let note = match chosen {
                        "power-saver" => tr!("Slower, for longer battery life"),
                        "performance" => tr!("Uses more energy"),
                        _ => "",
                    };
                    row("profile-r", tr!("Power mode"), note, page, |page| {
                        let all = text(profile, "all").split_whitespace().map(|p| match p {
                            "power-saver" => (p, tr!("Low Power")),
                            "balanced" => (p, trc!("power", "Balanced")),
                            "performance" => (p, tr!("High Performance")),
                            other => (other, other),
                        });
                        let all: Vec<_> = all.collect();
                        let props = [
                            val("options", options(&all)),
                            val("value", chosen),
                            val("events", "change"),
                        ];
                        page.put("segmented", "choose-profile", &props);
                    });
                }
            });
        }
        if let Some(light) = self.all("backlight").first() {
            card("light", tr!("Display"), page, |page| {
                let level = self.level(light, "level");
                let note = formats::percent(level);
                let names = "sf:sun.max.fill fd:display-brightness";
                row_with_icon("bright", names, tr!("Brightness"), &note, page, |page| {
                    slider(&format!("level-{}", local(light)), level, page);
                });
            });
        }
    }

    pub fn find(&self, id: &str) -> Option<&Object> {
        let all = KINDS.iter().flat_map(|k| self.tree.objects_of_type(k));
        all.into_iter().find(|o| local(o) == id)
    }

    pub fn ask(&mut self, target: String) {
        let id = target.rsplit(':').next().unwrap_or(&target);
        self.focus = Some((format!("password-{id}"), self.seat.clone()));
        self.asking = Some((target, String::new()));
    }

    pub fn connect(&mut self, target: String, password: Option<&str>, out: &SharedOut) {
        self.errors.remove(&target);
        let number = self.number();
        let props: Vec<Prop> = password.map(|p| val("password", p)).into_iter().collect();
        out.batch(|em| em.request("connect", number, &target, &props));
        self.requests.insert(number, target);
    }

    /// Requests are numbered here for all of Settings.
    pub fn launch(&mut self, app: String, props: &[Prop], out: &SharedOut) {
        let number = self.number();
        out.batch(|em| em.request("launch", number, &app, props));
    }

    /// `.connect`, and those that a sheet has asked for
    pub fn answer(&mut self, number: u64, props: &[Prop], out: &SharedOut) {
        if let Some(ask) = self.asks.remove(&number) {
            return self.answer_sheet(&ask, props, out);
        }
        let Some(target) = self.requests.remove(&number) else {
            return;
        };
        if let Some(error) = get(props, "error") {
            match error {
                "password" => self.ask(target.clone()),
                // Networks of companies want more than a password.
                "login" => return self.open_join(Some(target), out),
                _ => {}
            }
            self.errors.insert(target, error.to_owned());
        }
    }

    /// Returns whether it was something of this.
    pub fn event(&mut self, kind: &str, id: &str, props: &[Prop], out: &SharedOut) -> bool {
        if self.sheet_event(kind, id, props, out) || self.system_event(kind, id, props, out) {
            return true;
        }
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
            ("press", "host", page) => {
                if let Some(host) = self.first("host-settings") {
                    tell("show", &host.id, &[val("page", page)]);
                }
                return true;
            }
            ("fire", "level", "time") => {
                self.listen(out);
                return true;
            }
            ("press", "wifi", "all") => {
                self.has_all = true;
                return true;
            }
            ("input", "wifi", "find") => {
                value.clone_into(&mut self.query);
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
                let is_enterprise = text(object, "security") == "enterprise";
                self.errors.remove(&target);
                if needs_password && is_enterprise {
                    self.open_join(Some(target), out);
                } else if needs_password {
                    self.seat = get(props, "seat").unwrap_or_default().to_owned();
                    self.ask(target);
                } else {
                    self.connect(target, None, out);
                }
            }
            ("press", "disconnect") => tell(what, &target, &[]),
            ("press", "details") => self.open_details(target, out),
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
