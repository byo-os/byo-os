//! What `byo-hardware` says about sound, in the way that people think of it.

use std::collections::HashMap;

use byo::tree::ObjectTree;
use byo_kit::apps::rank;
use byo_kit::objects::{Object, is, text};
use byo_kit::{tr, trc};

/// Where someone has put a slider, by the ID of the object, and whether they have let go of it
pub type Wanted = HashMap<String, (f64, bool)>;

/// All IDs here are those that `byo-hardware` gives, without its name.
#[derive(Debug, Clone, PartialEq)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub is_output: bool,
    pub is_chosen: bool,
    pub volume: f64,
    pub is_muted: bool,
    /// Nobody can change its volume.
    pub is_fixed: bool,
}

/// Something that an app plays or records
#[derive(Debug, Clone, PartialEq)]
pub struct Stream {
    pub id: String,
    pub name: String,
    pub detail: String,
    /// Names for an `icon`
    pub icon: String,
    app: String,
    pub is_output: bool,
    pub volume: f64,
    pub is_muted: bool,
    pub is_fixed: bool,
    /// Where it plays to or records from
    pub device: String,
    /// Someone has chosen that. Otherwise, it is the default one.
    pub has_chosen: bool,
}

/// All that an app plays, or all that it records
#[derive(Debug, Clone, PartialEq)]
pub struct Group {
    pub streams: Vec<Stream>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Port {
    pub id: String,
    pub of: String,
    /// It gives sound.
    pub is_out: bool,
    pub is_monitor: bool,
    pub label: String,
    number: u64,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Model {
    /// The name of the service, or nothing if there is no sound
    service: String,
    pub can_link: bool,
    pub can_hear: bool,
    pub devices: Vec<Device>,
    pub streams: Vec<Stream>,
    pub ports: Vec<Port>,
    /// From one port to another
    pub links: Vec<(String, String)>,
}

fn local(id: &str) -> &str {
    id.rsplit(':').next().unwrap_or(id)
}

fn number(object: &Object, name: &str) -> f64 {
    let number = text(object, name).parse().ok();
    number.filter(|n: &f64| n.is_finite()).unwrap_or(0.0)
}

/// What the channel of a port is called
fn channel(object: &Object) -> String {
    let channel = text(object, "channel");
    let known = match channel {
        "FL" => trc!("sound", "Left"),
        "FR" => tr!("Right"),
        "MONO" => trc!("sound", "Mono"),
        "FC" => trc!("loudspeaker", "Center"),
        "LFE" => tr!("Subwoofer"),
        "RL" => tr!("Rear left"),
        "RR" => tr!("Rear right"),
        "SL" => tr!("Side left"),
        "SR" => tr!("Side right"),
        _ => "",
    };
    let aux = channel
        .strip_prefix("AUX")
        .and_then(|n| n.parse::<u32>().ok());
    match (known, aux, channel) {
        ("", Some(n), _) => tr!("Channel {number}", number = n.saturating_add(1)),
        ("", None, "") => text(object, "name").to_owned(),
        ("", None, other) => other.to_owned(),
        (known, ..) => known.to_owned(),
    }
}

/// The names of its icon: that of the installed app if there is one, or what it says itself
fn icon(stream: &Object, apps: &[&Object]) -> String {
    let id = text(stream, "app-id");
    let ranked = apps.iter().filter_map(|app| {
        let rank = rank(id, text(app, "app-id"), &app.id)?;
        Some(((rank, is(app, "hidden"), &app.id), local(&app.id)))
    });
    let app = ranked.min().map(|(_, id)| id);
    let app = app.map(|id| format!("app:{id} ")).unwrap_or_default();
    // It is a name of others, and only one of an icon if it looks like that.
    let own = text(stream, "icon");
    let is_name = |c: char| c.is_ascii_alphanumeric() || "-_.".contains(c);
    let own = match !own.is_empty() && own.chars().all(is_name) {
        true => format!("fd:{own} "),
        false => String::new(),
    };
    format!("{app}{own}sf:app.fill fd:application-x-executable")
}

impl Model {
    pub fn read(tree: &ObjectTree, wanted: &Wanted) -> Self {
        let systems = tree.objects_of_type("audio-system");
        let Some(system) = systems.first() else {
            return Self::default();
        };
        let volume = |object: &Object| match wanted.get(&object.id) {
            Some((volume, _)) => *volume,
            None => number(object, "volume"),
        };
        let devices = tree.objects_of_type("audio-device").into_iter();
        let devices = devices.map(|d| Device {
            id: local(&d.id).to_owned(),
            name: text(d, "name").to_owned(),
            is_output: text(d, "direction") == "output",
            is_chosen: is(d, "chosen"),
            volume: volume(d),
            is_muted: is(d, "muted"),
            is_fixed: is(d, "fixed"),
        });
        let apps = tree.objects_of_type("application");
        let streams = tree.objects_of_type("audio-stream").into_iter();
        let streams = streams.map(|s| Stream {
            id: local(&s.id).to_owned(),
            name: text(s, "name").to_owned(),
            detail: text(s, "detail").to_owned(),
            icon: icon(s, &apps),
            app: text(s, "app-id").to_owned(),
            is_output: text(s, "direction") != "input",
            volume: volume(s),
            is_muted: is(s, "muted"),
            is_fixed: is(s, "fixed"),
            device: local(text(s, "device")).to_owned(),
            has_chosen: is(s, "device-chosen"),
        });
        let ports = tree.objects_of_type("audio-port").into_iter();
        let ports = ports.map(|p| Port {
            id: local(&p.id).to_owned(),
            of: local(text(p, "of")).to_owned(),
            is_out: text(p, "direction") == "output",
            is_monitor: is(p, "monitor"),
            label: channel(p),
            number: text(p, "number").parse().unwrap_or(0),
        });
        let links = tree.objects_of_type("audio-link").into_iter();
        let end = |link: &Object, name: &str| local(text(link, name)).to_owned();
        let links = links.map(|l| (end(l, "from"), end(l, "to")));
        let mut model = Self {
            service: system.id.rsplit_once(':').map_or("", |(s, _)| s).to_owned(),
            can_link: is(system, "links"),
            can_hear: is(system, "levels"),
            devices: devices.collect(),
            streams: streams.collect(),
            ports: ports.collect(),
            links: links.collect(),
        };
        let name = |name: &str, id: &str| (name.to_lowercase(), id.to_owned());
        model.devices.sort_by_key(|d| name(&d.name, &d.id));
        model.streams.sort_by_key(|s| name(&s.name, &s.id));
        model.ports.sort_by_key(|p| (p.number, p.id.clone()));
        model.links.sort();
        model
    }

    pub fn is_there(&self) -> bool {
        !self.service.is_empty()
    }

    /// What others know something of the service as
    pub fn whole(&self, id: &str) -> String {
        format!("{}:{id}", self.service)
    }

    pub fn devices(&self, is_output: bool) -> impl Iterator<Item = &Device> {
        let devices = self.devices.iter();
        devices.filter(move |d| d.is_output == is_output)
    }

    /// The one that is used if nobody has chosen another one
    pub fn usual(&self, is_output: bool) -> Option<&Device> {
        let mut devices = self.devices(is_output);
        devices.find(|d| d.is_chosen)
    }

    /// Those of each app are together, in the order of their names.
    pub fn groups(&self, is_output: bool) -> Vec<Group> {
        let mut groups: Vec<Group> = Vec::new();
        for stream in self.streams.iter().filter(|s| s.is_output == is_output) {
            let mut all = groups.iter_mut();
            match all.find(|g| g.key() == stream.key()) {
                Some(group) => group.streams.push(stream.clone()),
                None => groups.push(Group {
                    streams: vec![stream.clone()],
                }),
            }
        }
        groups
    }

    /// What a control is for: `all-` and the first stream for all of an app, or only the ID of something
    pub fn meant(&self, scope: &str) -> Vec<String> {
        let Some(first) = scope.strip_prefix("all-") else {
            let mut ids = self.devices.iter().map(|d| &d.id);
            let is_device = ids.any(|id| id == scope);
            let is_stream = self.streams.iter().any(|s| s.id == scope);
            return if is_device || is_stream {
                vec![scope.to_owned()]
            } else {
                Vec::new()
            };
        };
        let mut groups = [true, false].into_iter().flat_map(|o| self.groups(o));
        let group = groups.find(|g| g.streams.iter().any(|s| s.id == first));
        let streams = group.map(|g| g.streams).unwrap_or_default();
        streams.into_iter().map(|s| s.id).collect()
    }

    /// Whether all of these are muted
    pub fn is_muted(&self, ids: &[String]) -> bool {
        let devices = self.devices.iter().map(|d| (&d.id, d.is_muted));
        let streams = self.streams.iter().map(|s| (&s.id, s.is_muted));
        let mut all = devices.chain(streams).filter(|(id, _)| ids.contains(id));
        all.all(|(_, is_muted)| is_muted)
    }
}

impl Stream {
    fn key(&self) -> &str {
        if self.app.is_empty() {
            &self.name
        } else {
            &self.app
        }
    }

    /// What is chosen in its menu: `default`, or a device
    pub fn choice(&self) -> &str {
        if self.has_chosen {
            &self.device
        } else {
            "default"
        }
    }
}

impl Group {
    fn key(&self) -> &str {
        self.first().key()
    }

    pub fn first(&self) -> &Stream {
        &self.streams[0]
    }

    /// The loudest
    pub fn volume(&self) -> f64 {
        self.streams.iter().map(|s| s.volume).fold(0.0, f64::max)
    }

    pub fn is_muted(&self) -> bool {
        self.streams.iter().all(|s| s.is_muted)
    }

    /// `None` if they have different ones
    pub fn choice(&self) -> Option<&str> {
        let choice = self.first().choice();
        let is_same = self.streams.iter().all(|s| s.choice() == choice);
        is_same.then_some(choice)
    }
}
