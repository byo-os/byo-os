//! Volume, networks, brightness and the battery: a button in the bar, what it opens, and the keys
//! for them. `byo-hardware` has all of it, as objects (see `HARDWARE.md`).

use std::collections::HashMap;
use std::fmt::Write;
use std::time::{Duration, Instant};

use byo::Prop;
use byo::tree::ObjectTree;
use byo_kit::objects::{is, text};
use byo_kit::{tr, trc};

use crate::Object;
use crate::draw::{Look, Part, quote};

/// Keys that keyboards have for these things, and what they are called here
pub const KEYS: [(&str, &str); 9] = [
    ("louder", "AudioVolumeUp"),
    ("quieter", "AudioVolumeDown"),
    ("mute", "AudioVolumeMute"),
    ("mute-input", "MicrophoneVolumeMute"),
    ("brighter", "BrightnessUp"),
    ("darker", "BrightnessDown"),
    ("play-pause", "MediaPlayPause"),
    ("next", "MediaTrackNext"),
    ("previous", "MediaTrackPrevious"),
];

/// How much a key changes
const STEP: f64 = 0.05;

/// How long what a key did can be seen
const SHOWN: Duration = Duration::from_millis(1400);

/// A new value isn't there at once, but a slider should stay where someone has put it.
const LAG: Duration = Duration::from_millis(900);

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Hint {
    Volume,
    Input,
    Light,
}

#[derive(Default)]
pub struct Controls {
    /// Notifications are only in their list.
    pub is_quiet: bool,
    pub is_open: bool,
    /// When the keyboard on the screen is there, as the setting says
    pub keyboard: String,
    /// What that was before someone wanted it always
    usual_keyboard: String,
    /// The same for the controller on the screen
    pub controller: String,
    usual_controller: String,
    /// What a key has changed, until when that is shown
    hint: Option<(Hint, Instant)>,
    /// What was asked for, by object
    wanted: HashMap<String, (f64, Instant)>,
}

/// Something to say to an object
pub struct Order {
    pub kind: &'static str,
    pub target: String,
    pub props: Vec<Prop>,
}

fn set(target: &Object, name: &str, value: impl Into<String>) -> Order {
    Order {
        kind: "set",
        target: target.id.clone(),
        props: vec![Prop::val(name.to_owned(), value.into())],
    }
}

pub fn device<'a>(tree: &'a ObjectTree, direction: &str) -> Option<&'a Object> {
    let mut devices = tree.objects_of_type("audio-device").into_iter();
    devices.find(|d| is(d, "chosen") && text(d, "direction") == direction)
}

pub fn first<'a>(tree: &'a ObjectTree, kind: &str) -> Option<&'a Object> {
    tree.objects_of_type(kind).into_iter().next()
}

pub fn radio<'a>(tree: &'a ObjectTree, kind: &str) -> Option<&'a Object> {
    let mut radios = tree.objects_of_type("radio").into_iter();
    radios.find(|r| text(r, "kind") == kind)
}

/// The network that everything goes through
pub fn network(tree: &ObjectTree) -> Option<&Object> {
    let networks = tree.objects_of_type("network").into_iter();
    let used = networks.filter(|n| matches!(text(n, "state"), "connected" | "connecting"));
    used.min_by_key(|n| match text(n, "kind") {
        "wired" => 0,
        "wifi" => 1,
        _ => 2,
    })
}

pub fn volume_icon(level: f64, is_muted: bool) -> &'static str {
    match level {
        _ if is_muted => "sf:speaker.slash.fill fd:audio-volume-muted",
        ..0.01 => "sf:speaker.fill fd:audio-volume-low",
        ..0.34 => "sf:speaker.wave.1.fill fd:audio-volume-low",
        ..0.67 => "sf:speaker.wave.2.fill fd:audio-volume-medium",
        _ => "sf:speaker.wave.3.fill fd:audio-volume-high",
    }
}

fn battery_icon(battery: &Object) -> &'static str {
    let level = text(battery, "level").parse().unwrap_or(0.0);
    match (text(battery, "state"), level) {
        ("discharging", ..13.0) => "sf:battery.0 fd:battery-caution",
        ("discharging", ..38.0) => "sf:battery.25 fd:battery-low",
        ("discharging", ..63.0) => "sf:battery.50 fd:battery-good",
        ("discharging", ..88.0) => "sf:battery.75 fd:battery-good",
        ("discharging", _) => "sf:battery.100 fd:battery-full",
        _ => "sf:battery.100.bolt fd:battery-full-charging",
    }
}

/// How full it is, for people
fn level_text(battery: &Object) -> String {
    let level: f64 = text(battery, "level").parse().unwrap_or(0.0);
    byo_kit::formats::percent(level / 100.0)
}

/// How long the battery lasts or takes, for people
pub fn battery_text(battery: &Object) -> String {
    let time = text(battery, "left").parse::<f64>().ok().map(|s| {
        let minutes = (s / 60.0).round() as u64;
        match (minutes / 60, minutes % 60) {
            (0, minutes) => tr!("{minutes} min", minutes),
            (hours, 0) => tr!("{hours} h", hours),
            (hours, minutes) => tr!("{hours} h {minutes} min", hours, minutes),
        }
    });
    match (text(battery, "state"), time) {
        ("charging", Some(time)) => tr!("{time} until full", time),
        ("charging", None) => tr!("Charging").to_owned(),
        ("full", _) => tr!("Fully charged").to_owned(),
        ("holding", _) => tr!("Plugged in, not charging").to_owned(),
        (_, Some(time)) => tr!("{time} remaining", time),
        (_, None) => tr!("On battery power").to_owned(),
    }
}

/// The setting for the keyboard on the screen if that is always there, also if nothing takes text
const PINNED: &str = "pinned";

/// The setting for the controller on the screen if it is there without a game, too
const ALWAYS: &str = "always";

impl Controls {
    pub fn is_keyboard_pinned(&self) -> bool {
        self.keyboard == PINNED
    }

    /// The setting says when it is there.
    pub fn hear_keyboard(&mut self, value: &str) {
        if value != PINNED {
            self.usual_keyboard = value.to_owned();
        }
        self.keyboard = value.to_owned();
    }

    /// Have the keyboard there always, or as it was before. Returns the new value of the setting.
    pub fn pin_keyboard(&mut self, is_pinned: bool) -> String {
        self.keyboard = match is_pinned {
            true => PINNED.to_owned(),
            false if self.usual_keyboard.is_empty() => "auto".to_owned(),
            false => self.usual_keyboard.clone(),
        };
        self.keyboard.clone()
    }

    pub fn is_controller_shown(&self) -> bool {
        self.controller == ALWAYS
    }

    pub fn hear_controller(&mut self, value: &str) {
        if value != ALWAYS {
            self.usual_controller = value.to_owned();
        }
        self.controller = value.to_owned();
    }

    /// Have the controller there always, or as it was before. Returns the new value of the setting.
    pub fn show_controller(&mut self, is_shown: bool) -> String {
        self.controller = match is_shown {
            true => ALWAYS.to_owned(),
            false if self.usual_controller.is_empty() => "auto".to_owned(),
            false => self.usual_controller.clone(),
        };
        self.controller.clone()
    }

    /// How loud or bright something is, or is about to be
    pub fn level(&self, object: &Object, name: &str) -> f64 {
        match self.wanted.get(&object.id) {
            Some((level, _)) => *level,
            None => text(object, name).parse().unwrap_or(0.0),
        }
    }

    fn change(&mut self, object: &Object, name: &str, level: f64, now: Instant) -> Order {
        let level = (level.clamp(0.0, 1.0) * 100.0).round() / 100.0;
        self.wanted.insert(object.id.clone(), (level, now + LAG));
        set(object, name, level.to_string())
    }

    /// When something here is over
    pub fn next_expiry(&self) -> Option<Instant> {
        let wanted = self.wanted.values().map(|(_, until)| *until);
        wanted.chain(self.hint.map(|(_, until)| until)).min()
    }

    pub fn expire(&mut self, now: Instant) {
        self.wanted.retain(|_, (_, until)| *until > now);
        self.hint = self.hint.take_if(|(_, until)| *until > now);
    }

    /// One of [`KEYS`] was pressed. The rest of them are for media players.
    pub fn key(&mut self, name: &str, tree: &ObjectTree, now: Instant) -> Vec<Order> {
        let (hint, step) = match name {
            "louder" => (Hint::Volume, STEP),
            "quieter" => (Hint::Volume, -STEP),
            "mute" => (Hint::Volume, 0.0),
            "mute-input" => (Hint::Input, 0.0),
            "brighter" => (Hint::Light, STEP),
            "darker" => (Hint::Light, -STEP),
            _ => return Vec::new(),
        };
        let (object, level) = match hint {
            Hint::Volume => (device(tree, "output"), "volume"),
            Hint::Input => (device(tree, "input"), "volume"),
            Hint::Light => (first(tree, "backlight"), "level"),
        };
        let Some(object) = object else {
            return Vec::new();
        };
        self.hint = Some((hint, now + SHOWN));
        let is_muted = is(object, "muted");
        if step == 0.0 {
            return vec![set(object, "muted", (!is_muted).to_string())];
        }
        // Someone who wants it louder wants to hear it.
        let unmute = (is_muted && step > 0.0).then(|| set(object, "muted", "false"));
        let new = self.level(object, level) + step;
        let change = self.change(object, level, new, now);
        unmute.into_iter().chain([change]).collect()
    }

    /// Something in the card was used.
    pub fn event(
        &mut self,
        kind: &str,
        view: &str,
        props: &[Prop],
        tree: &ObjectTree,
        now: Instant,
    ) -> Vec<Order> {
        let value = byo_kit::props::get(props, "value").unwrap_or_default();
        let level = value.parse::<f64>().ok();
        let checked = byo_kit::props::get(props, "checked").unwrap_or("false");
        let output = device(tree, "output");
        let order = match (kind, view, level) {
            ("input" | "change", "ctl-volume", Some(level)) => {
                output.map(|o| self.change(o, "volume", level, now))
            }
            ("input" | "change", "ctl-light", Some(level)) => {
                first(tree, "backlight").map(|o| self.change(o, "level", level, now))
            }
            ("click", "ctl-mute", _) => {
                output.map(|o| set(o, "muted", (!is(o, "muted")).to_string()))
            }
            ("change", "ctl-output", _) => tree
                .get(&value.to_owned())
                .map(|o| set(o, "chosen", "true")),
            ("change", "ctl-wifi", _) => radio(tree, "wifi").map(|o| set(o, "on", checked)),
            ("change", "ctl-bluetooth", _) => {
                radio(tree, "bluetooth").map(|o| set(o, "on", checked))
            }
            ("change", "ctl-profile", _) => {
                first(tree, "power-profile").map(|o| set(o, "chosen", value))
            }
            _ => None,
        };
        order.into_iter().collect()
    }
}

pub fn is_low(battery: &Object) -> bool {
    let level: f64 = text(battery, "level").parse().unwrap_or(100.0);
    level <= 20.0 && text(battery, "state") == "discharging"
}

/// What the button can have icons for on this computer: names in the settings and for people, and an icon
pub fn icons(tree: &ObjectTree) -> Vec<(&'static str, &'static str, &'static str)> {
    let has_network = network(tree).is_some() || radio(tree, "wifi").is_some();
    let network = ("network", tr!("Network"), "sf:wifi fd:network-wireless");
    let sound = "sf:speaker.wave.2.fill fd:audio-volume-medium";
    let battery = "sf:battery.100 fd:battery-full";
    let all = [
        (network, has_network),
        (
            ("sound", tr!("Sound"), sound),
            device(tree, "output").is_some(),
        ),
        (
            ("battery", tr!("Battery"), battery),
            first(tree, "battery").is_some(),
        ),
    ];
    let there = all.into_iter().filter(|(_, is_there)| *is_there);
    there.map(|(icon, _)| icon).collect()
}

/// The one in the bar. `is_shown` says whether someone wants to see one of the
/// [`icons`], by its name and whether there is something special about it.
pub fn button(
    controls: &Controls,
    tree: &ObjectTree,
    is_shown: impl Fn(&str, bool) -> bool,
    look: &Look,
) -> Part {
    let mut icons = Vec::new();
    let wifi = radio(tree, "wifi");
    let used = network(tree);
    let is_offline = used.is_none_or(|n| text(n, "state") == "connecting");
    if is_shown("network", is_offline) {
        match used {
            Some(n) if text(n, "kind") == "wired" => {
                icons.push("sf:cable.connector fd:network-wired");
            }
            Some(_) => icons.push("sf:wifi fd:network-wireless"),
            None if wifi.is_some() => icons.push("sf:wifi.slash fd:network-wireless-offline"),
            None => {}
        }
    }
    let output = device(tree, "output");
    if let Some(output) = output.filter(|o| is_shown("sound", is(o, "muted"))) {
        let level = controls.level(output, "volume");
        icons.push(volume_icon(level, is(output, "muted")));
    }
    let battery = first(tree, "battery").filter(|b| is_shown("battery", is_low(b)));
    icons.extend(battery.map(battery_icon));
    let has_light = first(tree, "backlight").is_some();
    if icons.is_empty() && has_light {
        icons.push("sf:sun.max.fill fd:display-brightness");
    }
    if controls.is_quiet {
        icons.push("sf:bell.slash.fill fd:notifications-disabled");
    }
    if icons.is_empty() {
        // All that it could show is hidden or not there, but one still needs what it opens, which has the widgets, too.
        icons.push("sf:slider.horizontal.3 fd:preferences-system");
    }
    let mut inside = String::new();
    for (i, icon) in icons.iter().enumerate() {
        let _ = writeln!(inside, "+icon ctl-i{i} name=\"{icon}\" size=18");
    }
    if let Some(battery) = battery.filter(|b| is_low(b)) {
        let _ = writeln!(
            inside,
            "+text ctl-low content={} class=\"text-xs text-red-500\"",
            quote(&level_text(battery))
        );
    }
    let back = if controls.is_open { look.button } else { "" };
    let commands = format!(
        "+view controls events=\"click, scroll\"
            class=\"flex flex-row items-center gap-2 h-6 px-2 rounded {back}\" {{ {inside} }}"
    );
    Part::new("controls", commands)
}

fn row(id: &str, icon: &str, inside: &str) -> String {
    format!(
        "+view {id} class=\"flex flex-row items-center gap-3 min-h-[32px]\" {{
            +icon {id}-icon name=\"{icon}\" size=22 class=\"flex-none\" {inside} }}\n"
    )
}

/// A switch for something, with what it is connected to
fn switch(id: &str, icon: &str, label: &str, note: &str, is_on: bool, look: &Look) -> String {
    let shown = if note.is_empty() { "hidden" } else { "flex" };
    row(
        &format!("{id}-row"),
        icon,
        &format!(
            "+view {id}-what class=\"flex flex-col flex-1 min-w-0\" {{
                +text {id}-label content={} class=\"text-sm {}\"
                +view {id}-note class=\"{shown}\" {{
                    +text {id}-note-t content={} class=\"text-xs {}\" }} }}
             +switch {id} checked={is_on} events=change",
            quote(label),
            look.text,
            quote(note),
            look.faint
        ),
    )
}

pub fn slider(id: &str, level: f64) -> String {
    format!(
        "+view {id}-box class=\"flex flex-col flex-1 min-w-0\" {{
            +slider {id} min=0 max=1 step=0.01 value={level} plain events=\"input,change\" }}"
    )
}

/// How high the card can be, with the bar and a dock around it
fn room(tree: &ObjectTree) -> f64 {
    let screens = tree.objects_of_type("screen");
    let screen = screens.iter().find(|s| is(s, "main")).or(screens.first());
    let height = screen.and_then(|s| text(s, "height").parse::<f64>().ok());
    (height.unwrap_or(800.0) - 120.0).clamp(240.0, 1000.0)
}

/// What the button opens
pub fn card(controls: &Controls, tree: &ObjectTree, look: &Look) -> Part {
    let most = room(tree);
    let mut groups: Vec<String> = Vec::new();
    let mut radios = String::new();
    let used = network(tree);
    if let Some(wifi) = radio(tree, "wifi") {
        let is_on = is(wifi, "on");
        let used = used.filter(|n| text(n, "kind") == "wifi");
        let note = match used.map(|n| (text(n, "name"), text(n, "state"))) {
            _ if !is_on => tr!("Off").to_owned(),
            Some((name, "connecting")) => tr!("Connecting to {name}…", name),
            Some((name, _)) => name.to_owned(),
            None => tr!("Not connected").to_owned(),
        };
        let icon = match is_on {
            true => "sf:wifi fd:network-wireless",
            false => "sf:wifi.slash fd:network-wireless",
        };
        radios += &switch("ctl-wifi", icon, "Wi-Fi", &note, is_on, look);
    }
    if let Some(bluetooth) = radio(tree, "bluetooth") {
        let is_on = is(bluetooth, "on");
        let devices = tree.objects_of_type("bluetooth-device").into_iter();
        let used = devices.filter(|d| text(d, "state") == "connected");
        let used: Vec<_> = used.map(|d| text(d, "name")).collect();
        let note = match used.is_empty() {
            _ if !is_on => tr!("Off").to_owned(),
            true => tr!("On").to_owned(),
            false => byo_kit::formats::list(&used),
        };
        let icon = "fd:bluetooth sf:wave.3.right";
        radios += &switch("ctl-bluetooth", icon, tr!("Bluetooth"), &note, is_on, look);
    }
    let icon = "sf:bell.slash.fill fd:notifications-disabled";
    let is_quiet = controls.is_quiet;
    radios += &switch("ctl-quiet", icon, tr!("Do Not Disturb"), "", is_quiet, look);
    let icon = "sf:keyboard fd:input-keyboard-virtual";
    let is_pinned = controls.is_keyboard_pinned();
    let label = tr!("Always Show Keyboard");
    radios += &switch("ctl-keyboard", icon, label, "", is_pinned, look);
    let icon = "sf:gamecontroller.fill fd:input-gaming";
    let is_shown = controls.is_controller_shown();
    let label = tr!("On-Screen Controller");
    radios += &switch("ctl-controller", icon, label, "", is_shown, look);
    groups.push(radios);

    let mut levels = String::new();
    if let Some(output) = device(tree, "output") {
        let level = controls.level(output, "volume");
        let icon = volume_icon(level, is(output, "muted"));
        let _ = writeln!(
            levels,
            "+view ctl-volume-row class=\"flex flex-row items-center gap-3 min-h-[32px]\" {{
                +view ctl-mute events=click class=\"flex-none\" {{
                    +icon ctl-mute-i name=\"{icon}\" size=22 class=\"pointer-events-none\" }}
                {} }}",
            slider("ctl-volume", level)
        );
        let outputs = tree.objects_of_type("audio-device").into_iter();
        let outputs = outputs.filter(|d| text(d, "direction") == "output");
        let options = outputs.map(|d| format!("{}={}", d.id, text(d, "name")));
        let options: Vec<_> = options.collect();
        if options.len() > 1 {
            let _ = writeln!(
                levels,
                "+select ctl-output options={} value={} class=\"w-full\" events=change",
                quote(&options.join("\n")),
                quote(&output.id)
            );
        }
    }
    if let Some(light) = first(tree, "backlight") {
        let level = controls.level(light, "level");
        let icon = "sf:sun.max.fill fd:display-brightness";
        levels += &row("ctl-light-row", icon, &slider("ctl-light", level));
    }
    groups.push(levels);

    let mut power = String::new();
    if let Some(battery) = first(tree, "battery") {
        let words = format!(
            "+view ctl-battery-what class=\"flex flex-col flex-1 min-w-0\" {{
                +text ctl-battery-l content={} class=\"text-sm {}\"
                +text ctl-battery-t content={} class=\"text-xs {}\" }}",
            quote(&level_text(battery)),
            look.text,
            quote(&battery_text(battery)),
            look.faint
        );
        power += &row("ctl-battery", battery_icon(battery), &words);
    }
    if let Some(profile) = first(tree, "power-profile") {
        let options = text(profile, "all").split_whitespace().map(|p| {
            let label = match p {
                "power-saver" => tr!("Low Power"),
                "balanced" => trc!("power", "Balanced"),
                "performance" => trc!("power", "Performance"),
                other => other,
            };
            format!("{p}={label}")
        });
        let options: Vec<_> = options.collect();
        let _ = writeln!(
            power,
            "+segmented ctl-profile options={} value={} events=change class=\"w-full\"",
            quote(&options.join("\n")),
            quote(text(profile, "chosen"))
        );
    }
    groups.push(power);
    // What is in it, and where, is up to `byo-widgets`.
    groups.push("+widget-board ctl-widgets place=control-center class=\"w-full\"".to_owned());
    groups.push(format!(
        "+button ctl-settings label={} size=sm variant=bubble events=press",
        quote(tr!("Settings…"))
    ));

    let mut inside = String::new();
    let groups = groups.iter().filter(|g| !g.is_empty());
    for (i, group) in groups.enumerate() {
        if i > 0 {
            let _ = writeln!(
                inside,
                "+view ctl-line{i} class=\"w-full h-px skin-separator skin-tile-line\""
            );
        }
        // Some are only one thing, which has no need for something around it.
        let _ = match group.starts_with("+button") || group.starts_with("+widget-board") {
            true => writeln!(inside, "{group}"),
            false => writeln!(
                inside,
                "+view ctl-group{i} class=\"w-full flex flex-col gap-2 skin-tile-group\" {{ {group} }}"
            ),
        };
    }
    let commands = format!(
        "+view ctl class=\"flex flex-col ms-10 overflow-clip pointer-events-auto {}\" {{
            +scroll-view controls-scroll events=none class=\"w-full flex-col gap-2 p-3 max-h-[{most}px]\" {{
                {inside} }} }}",
        look.card
    );
    Part {
        keeps: true,
        ..Part::new("ctl", commands)
    }
}

/// What a key did, for a moment
pub fn hint(controls: &Controls, tree: &ObjectTree, look: &Look) -> Option<Part> {
    let (hint, _) = controls.hint?;
    let (object, name) = match hint {
        Hint::Volume => (device(tree, "output")?, "volume"),
        Hint::Input => (device(tree, "input")?, "volume"),
        Hint::Light => (first(tree, "backlight")?, "level"),
    };
    let is_muted = is(object, "muted");
    let level = controls.level(object, name);
    let icon = match hint {
        Hint::Volume => volume_icon(level, is_muted),
        Hint::Input if is_muted => "sf:mic.slash.fill fd:microphone-sensitivity-muted",
        Hint::Input => "sf:mic.fill fd:microphone-sensitivity-high",
        Hint::Light => "sf:sun.max.fill fd:display-brightness",
    };
    let color = if is_muted { "bg-fg-muted" } else { "bg-accent" };
    let commands = format!(
        "+view hint class=\"flex flex-row items-center gap-3 px-4 h-12 w-[260px]
                {} rounded-full\" {{
            +icon hint-i name=\"{icon}\" size=26 class=\"flex-none\"
            +view hint-line class=\"flex-1 h-1.5 rounded-full overflow-hidden {}\" {{
                +view hint-done class=\"h-1.5 rounded-full {color} transition-all duration-100\"
                    width=\"{:.0}%\" }} }}",
        look.card,
        look.line,
        level * 100.0
    );
    Some(Part {
        keeps: true,
        ..Part::new("hint", commands)
    })
}
