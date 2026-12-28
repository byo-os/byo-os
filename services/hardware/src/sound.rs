//! Loudspeakers, microphones, what plays and records, and what is connected to what, from PipeWire.
//!
//! `pw-dump` tells about everything that changes, and `wpctl`, `pw-metadata` and `pw-link` change it. They come
//! with it and with WirePlumber, and know better than we do how each device wants to be told.

use std::collections::{BTreeMap, HashMap};
use std::io::BufReader;
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use byo::Prop;
use byo_kit::out::{clean, flag, val};
use byo_kit::programs;
use byo_kit::props::get;
use serde_json::Value;
use tokio::sync::mpsc::UnboundedSender;

use crate::Input;
use crate::meter::{self, Meters};

/// What is new, as `pw-dump` says it
pub type News = Value;

/// What a program says as its target if it wants to have whatever is the default
const FOLLOW: i64 = -1;

#[derive(Debug, Default, Clone, PartialEq)]
struct Node {
    /// Such as `Audio/Sink`
    class: String,
    name: String,
    /// It stays the same for as long as it is there, unlike the ID, which others can have later.
    serial: i64,
    /// For people
    title: String,
    /// What it plays, if that isn't the title
    detail: String,
    app: String,
    icon: String,
    /// As people hear it: 1 is all of it
    volume: f64,
    is_muted: bool,
}

impl Node {
    fn is_stream(&self) -> bool {
        self.class.starts_with("Stream")
    }

    /// Whether sound goes to it, or comes from it if it is an app
    fn is_output(&self) -> bool {
        self.class.starts_with("Audio/Sink") || self.class.starts_with("Stream/Output")
    }
}

#[derive(Debug, Clone, PartialEq)]
struct Port {
    node: u64,
    /// It gives sound, as those of microphones do.
    is_out: bool,
    /// Its place among those of the node
    number: u64,
    /// Such as `FL`
    channel: String,
    name: String,
    /// It gives what a loudspeaker plays.
    is_monitor: bool,
}

/// From one port to another
type Link = (u64, u64);

/// Something for another program to do
#[derive(Debug, Clone, PartialEq)]
struct Task {
    /// Of several with the same, only the last one counts, as when someone moves a slider.
    key: String,
    program: &'static str,
    arguments: Vec<String>,
}

#[derive(Default)]
pub struct Sound {
    is_there: bool,
    nodes: BTreeMap<u64, Node>,
    ports: BTreeMap<u64, Port>,
    links: BTreeMap<u64, Link>,
    /// The serial numbers of the devices that someone has chosen for apps, by node
    targets: HashMap<u64, i64>,
    /// The names of those that are used if a program doesn't ask for one
    sink: String,
    source: String,
    /// What to do, for the thread that does it
    tasks: Option<Sender<Task>>,
    meters: Meters,
}

const CLASSES: [&str; 4] = [
    "Audio/Sink",
    "Audio/Source",
    "Stream/Output/Audio",
    "Stream/Input/Audio",
];

/// Whether it is something that people know about
fn is_known(class: &str, props: &Value) -> bool {
    let is_listening = |v: &Value| v.as_bool().unwrap_or_else(|| v.as_str() == Some("true"));
    CLASSES.iter().any(|c| class.starts_with(c))
        && !class.ends_with("/Internal")
        // Those that only show levels, such as our own
        && !is_listening(&props["stream.monitor"])
        && props["node.name"] != meter::NAME
}

/// A number that can also be written as text
fn whole(value: &Value) -> Option<i64> {
    value
        .as_i64()
        .or_else(|| value.as_str()?.trim().parse().ok())
}

/// The number in an ID of ours, such as `sound31`, also if it says whose it is
fn number(id: &str, kind: &str) -> Option<u64> {
    let id = id.rsplit(':').next()?;
    id.strip_prefix(kind)?.parse().ok()
}

impl Sound {
    /// PipeWire has ended, or something about it is new.
    pub fn change(&mut self, news: Option<News>) {
        let Some(news) = news else {
            self.is_there = false;
            self.nodes.clear();
            self.ports.clear();
            self.links.clear();
            self.targets.clear();
            self.meters.stop_all();
            return;
        };
        self.is_there = true;
        for object in news.as_array().into_iter().flatten() {
            self.change_one(object);
        }
        let nodes = &self.nodes;
        self.meters.keep(|id| nodes.contains_key(&id));
    }

    fn change_one(&mut self, object: &Value) {
        let Some(id) = object["id"].as_u64() else {
            return;
        };
        self.learn_defaults(object);
        let Some(info) = object["info"].as_object() else {
            if object.get("info").is_some() {
                self.remove(id);
            }
            return;
        };
        let props = info.get("props").unwrap_or(&Value::Null);
        let kind = object["type"].as_str().unwrap_or_default();
        let kind = kind.rsplit(':').next().unwrap_or_default();
        match kind {
            "Port" => self.change_port(id, &object["info"], props),
            "Link" => {
                let of = |name: &str| object["info"][name].as_u64();
                if let (Some(from), Some(to)) = (of("output-port-id"), of("input-port-id")) {
                    self.links.insert(id, (from, to));
                }
            }
            _ => self.change_node(id, &object["info"], props),
        }
    }

    /// Only what has changed is there.
    fn learn_defaults(&mut self, object: &Value) {
        for entry in object["metadata"].as_array().into_iter().flatten() {
            let value = &entry["value"];
            let name = value["name"].as_str().unwrap_or_default();
            match entry["key"].as_str() {
                Some("default.audio.sink") => name.clone_into(&mut self.sink),
                Some("default.audio.source") => name.clone_into(&mut self.source),
                Some("target.object") => {
                    let Some(node) = entry["subject"].as_u64() else {
                        continue;
                    };
                    match whole(value).filter(|serial| *serial != FOLLOW) {
                        Some(serial) => self.targets.insert(node, serial),
                        None => self.targets.remove(&node),
                    };
                }
                _ => {}
            }
        }
    }

    fn remove(&mut self, id: u64) {
        self.nodes.remove(&id);
        self.ports.remove(&id);
        self.links.remove(&id);
        self.targets.remove(&id);
    }

    fn change_port(&mut self, id: u64, info: &Value, props: &Value) {
        let Some(node) = whole(&props["node.id"]).and_then(|n| u64::try_from(n).ok()) else {
            return;
        };
        let text = |name: &str| clean(props[name].as_str().unwrap_or_default(), 100);
        let is_monitor = &props["port.monitor"];
        let port = Port {
            node,
            is_out: info["direction"] == "output" || props["port.direction"] == "out",
            number: whole(&props["port.id"]).map_or(0, |n| n.unsigned_abs()),
            channel: text("audio.channel"),
            name: text("port.name"),
            is_monitor: is_monitor.as_bool() == Some(true) || is_monitor == "true",
        };
        self.ports.insert(id, port);
    }

    fn change_node(&mut self, id: u64, info: &Value, props: &Value) {
        let text = |name: &str| props[name].as_str().unwrap_or_default().to_owned();
        let class = text("media.class");
        let is_there = self.nodes.contains_key(&id);
        if !(is_known(&class, props) || is_there && class.is_empty()) {
            return;
        }
        let node = self.nodes.entry(id).or_default();
        if !class.is_empty() {
            node.class = class;
            node.name = text("node.name");
            node.serial = whole(&props["object.serial"]).unwrap_or(id as i64);
            let titles = ["node.description", "node.nick", "node.name"];
            let titles = match node.class.starts_with("Stream") {
                true => ["application.name", "media.name", "node.name"],
                false => titles,
            };
            let title = titles.map(text).into_iter().find(|t| !t.is_empty());
            node.title = clean(&title.unwrap_or_default(), 200);
            node.app = clean(&text("application.process.binary"), 200);
            if node.is_stream() {
                let detail = clean(&text("media.name"), 200);
                node.detail = if detail == node.title {
                    String::new()
                } else {
                    detail
                };
                node.icon = clean(&text("application.icon-name"), 200);
            }
        }
        for props in info["params"]["Props"].as_array().into_iter().flatten() {
            if let Some(volumes) = props["channelVolumes"].as_array() {
                let loudest = volumes.iter().filter_map(Value::as_f64).fold(0.0, f64::max);
                // It is how much energy there is, and we hear that differently.
                node.volume = (loudest.cbrt() * 100.0).round() / 100.0;
            }
            if let Some(is_muted) = props["mute"].as_bool() {
                node.is_muted = is_muted;
            }
        }
    }

    /// The other ends of what is connected to a node
    fn connected(&self, id: u64) -> impl Iterator<Item = u64> + '_ {
        let node = |port: &u64| self.ports.get(port).map(|p| p.node);
        self.links.values().filter_map(move |(from, to)| {
            let (from, to) = (node(from)?, node(to)?);
            match id {
                id if id == from => Some(to),
                id if id == to => Some(from),
                _ => None,
            }
        })
    }

    pub fn objects(&self) -> Vec<(&'static str, String, Vec<Prop>)> {
        if !self.is_there {
            return Vec::new();
        }
        let system = vec![
            val("name", "PipeWire"),
            flag("streams"),
            flag("links"),
            flag("levels"),
        ];
        let mut all = vec![("audio-system", "audio".to_owned(), system)];
        for (id, node) in &self.nodes {
            let (kind, props) = match node.is_stream() {
                true => ("audio-stream", self.stream(*id, node)),
                false => ("audio-device", self.device(node)),
            };
            all.push((kind, format!("sound{id}"), props));
        }
        let ports = self.ports.iter();
        let ports = ports.filter(|(_, p)| self.nodes.contains_key(&p.node));
        all.extend(ports.map(|(id, port)| {
            let direction = if port.is_out { "output" } else { "input" };
            let mut props = vec![
                val("of", format!("sound{}", port.node)),
                val("direction", direction),
                val("name", port.name.as_str()),
                val("channel", port.channel.as_str()),
                val("number", port.number.to_string()),
            ];
            props.extend(port.is_monitor.then(|| flag("monitor")));
            ("audio-port", format!("port{id}"), props)
        }));
        let is_shown = |port: &u64| {
            let node = self.ports.get(port).map(|p| p.node);
            node.is_some_and(|n| self.nodes.contains_key(&n))
        };
        let links = self.links.iter();
        let links = links.filter(|(_, (from, to))| is_shown(from) && is_shown(to));
        all.extend(links.map(|(id, (from, to))| {
            let props = vec![
                val("from", format!("port{from}")),
                val("to", format!("port{to}")),
            ];
            ("audio-link", format!("link{id}"), props)
        }));
        all
    }

    fn device(&self, node: &Node) -> Vec<Prop> {
        let (direction, chosen) = match node.is_output() {
            true => ("output", &self.sink),
            false => ("input", &self.source),
        };
        let mut props = vec![
            val("name", node.title.as_str()),
            val("direction", direction),
        ];
        props.extend((*chosen == node.name).then(|| flag("chosen")));
        props.push(val("volume", node.volume.to_string()));
        props.extend(node.is_muted.then(|| flag("muted")));
        props
    }

    fn stream(&self, id: u64, node: &Node) -> Vec<Prop> {
        let direction = if node.is_output() { "output" } else { "input" };
        let mut props = vec![
            val("name", node.title.as_str()),
            val("app-id", node.app.as_str()),
            val("direction", direction),
        ];
        let more = [("detail", &node.detail), ("icon", &node.icon)];
        let more = more.into_iter().filter(|(_, text)| !text.is_empty());
        props.extend(more.map(|(name, text)| val(name, text.as_str())));
        props.push(val("volume", node.volume.to_string()));
        props.extend(node.is_muted.then(|| flag("muted")));
        let is_device = |n: &u64| self.nodes.get(n).is_some_and(|n| !n.is_stream());
        // What was chosen counts, also until it is connected.
        let target = self.targets.get(&id);
        let mut nodes = self.nodes.iter();
        let chosen = target.and_then(|t| nodes.find(|(_, n)| n.serial == *t));
        let chosen = chosen.map(|(id, _)| *id).filter(is_device);
        let used = chosen.or_else(|| self.connected(id).find(is_device));
        props.extend(used.map(|n| val("device", format!("sound{n}"))));
        props.extend(chosen.map(|_| flag("device-chosen")));
        props
    }

    // -- Changing it ------------------------------------------------------------

    fn send(&mut self, tasks: Vec<Task>) {
        let sender = self.tasks.get_or_insert_with(|| {
            let (sender, tasks) = channel();
            std::thread::spawn(move || work(&tasks));
            sender
        });
        for task in tasks {
            let _ = sender.send(task);
        }
    }

    /// Something for one of them, or for a port. Returns whether it was for us.
    pub fn message(&mut self, kind: &str, target: &str, props: &[Prop]) -> bool {
        if number(target, "sound").or(number(target, "port")).is_none() {
            return false;
        }
        let tasks = self.plan(kind, target, props);
        if !tasks.is_empty() {
            self.send(tasks);
        }
        true
    }

    fn plan(&self, kind: &str, target: &str, props: &[Prop]) -> Vec<Task> {
        match kind {
            "set" => number(target, "sound").map_or(Vec::new(), |id| self.set(id, props)),
            "link" | "unlink" => {
                let to = get(props, "to").unwrap_or_default();
                self.connect(target, to, kind == "link")
            }
            _ => Vec::new(),
        }
    }

    fn set(&self, id: u64, props: &[Prop]) -> Vec<Task> {
        let Some(node) = self.nodes.get(&id) else {
            return Vec::new();
        };
        let wpctl = |what: &str, value: Option<String>| Task {
            key: format!("{what} {id}"),
            program: "wpctl",
            arguments: [what.to_owned(), id.to_string()]
                .into_iter()
                .chain(value)
                .collect(),
        };
        let mut tasks = Vec::new();
        if let Some(volume) = get(props, "volume").and_then(|v| v.parse::<f64>().ok()) {
            // Louder than this only breaks ears and loudspeakers.
            let volume = if volume.is_finite() {
                volume.clamp(0.0, 1.5)
            } else {
                0.0
            };
            tasks.push(wpctl("set-volume", Some(format!("{volume:.2}"))));
        }
        if let Some(muted) = get(props, "muted") {
            let muted = if muted == "true" { "1" } else { "0" };
            tasks.push(wpctl("set-mute", Some(muted.to_owned())));
        }
        if get(props, "chosen") == Some("true") && !node.is_stream() {
            // One for outputs, and one for inputs
            let mut task = wpctl("set-default", None);
            task.key = format!("set-default {}", node.is_output());
            tasks.push(task);
        }
        if let Some(device) = get(props, "device").filter(|_| node.is_stream()) {
            tasks.extend(self.set_device(id, node, device));
        }
        tasks
    }

    /// Where an app plays to or records from. Without a device, it is the default one.
    fn set_device(&self, id: u64, node: &Node, device: &str) -> Option<Task> {
        let serial = match device {
            "" => FOLLOW,
            device => {
                let device = self.nodes.get(&number(device, "sound")?)?;
                let fits = !device.is_stream() && device.is_output() == node.is_output();
                fits.then_some(device.serial)?
            }
        };
        let id = id.to_string();
        let serial = serial.to_string();
        // It could be taken for an option, as it can begin with a dash.
        let all = [
            "-n",
            "default",
            "--",
            &id,
            "target.object",
            &serial,
            "Spa:Id",
        ];
        Some(Task {
            key: format!("target {id}"),
            program: "pw-metadata",
            arguments: all.map(str::to_owned).to_vec(),
        })
    }

    /// Ports that give or take sound, of a node or only one
    fn ends(&self, id: &str, is_out: bool) -> Vec<(u64, &Port)> {
        let fits = |port: &Port| port.is_out == is_out && self.nodes.contains_key(&port.node);
        if let Some(id) = number(id, "port") {
            let port = self.ports.get(&id).filter(|p| fits(p));
            return port.map(|p| (id, p)).into_iter().collect();
        }
        let node = number(id, "sound");
        let ports = self
            .ports
            .iter()
            .filter(|(_, p)| Some(p.node) == node && fits(p));
        let mut ports: Vec<_> = ports.map(|(id, port)| (*id, port)).collect();
        ports.sort_by_key(|(id, port)| (port.number, *id));
        ports
    }

    fn connect(&self, from: &str, to: &str, is_new: bool) -> Vec<Task> {
        let (outs, ins) = (self.ends(from, true), self.ends(to, false));
        let task = |arguments: Vec<String>, link: Link| Task {
            key: format!("link {} {}", link.0, link.1),
            program: "pw-link",
            arguments,
        };
        if is_new {
            let pairs = pairs(&outs, &ins).into_iter();
            let pairs = pairs.filter(|pair| !self.links.values().any(|l| l == pair));
            let new = pairs.map(|(from, to)| {
                task(
                    vec!["--".into(), from.to_string(), to.to_string()],
                    (from, to),
                )
            });
            return new.collect();
        }
        let has = |all: &[(u64, &Port)], id: u64| all.iter().any(|(i, _)| *i == id);
        let old = self.links.iter();
        let old = old.filter(|(_, (from, to))| has(&outs, *from) && has(&ins, *to));
        let old = old.map(|(id, link)| task(vec!["-d".into(), "--".into(), id.to_string()], *link));
        old.collect()
    }

    // -- Levels -----------------------------------------------------------------

    /// How loud something was since the last time someone has asked, from 0 to 1. This begins to listen, and
    /// stops some time after nobody asks any more. `None` if that isn't possible.
    pub fn level(&mut self, target: &str) -> Option<f64> {
        let id = number(target, "sound")?;
        let node = self.nodes.get(&id)?;
        // What an app records is what its device hears.
        if node.class.starts_with("Stream/Input") {
            return None;
        }
        let is_loudspeaker = node.class.starts_with("Audio/Sink");
        self.meters.level(id, node.serial, is_loudspeaker)
    }

    /// From time to time
    pub fn tidy(&mut self) {
        self.meters.tidy();
    }
}

/// Which port goes to which, so that left is left. One channel goes to both sides, and both go to one.
fn pairs(outs: &[(u64, &Port)], ins: &[(u64, &Port)]) -> Vec<Link> {
    if let ([(from, _)], ins) = (outs, ins) {
        let front = |p: &Port| matches!(p.channel.as_str(), "FL" | "FR");
        let has_front = ins.len() > 1 && ins.iter().any(|(_, p)| front(p));
        let ins = ins.iter().filter(|(_, p)| !has_front || front(p));
        return ins.map(|(to, _)| (*from, *to)).collect();
    }
    if let [(to, _)] = ins {
        return outs.iter().map(|(from, _)| (*from, *to)).collect();
    }
    let same = outs.iter().filter_map(|(from, port)| {
        let same = |p: &Port| !p.channel.is_empty() && p.channel == port.channel;
        let (to, _) = ins.iter().find(|(_, p)| same(p))?;
        Some((*from, *to))
    });
    let same: Vec<_> = same.collect();
    if !same.is_empty() {
        return same;
    }
    outs.iter()
        .zip(ins)
        .map(|((from, _), (to, _))| (*from, *to))
        .collect()
}

/// Only the last one of each kind, where that is
fn add(wanted: &mut Vec<Task>, task: Task) {
    wanted.retain(|t| t.key != task.key);
    wanted.push(task);
}

/// Do what was asked for.
fn work(tasks: &Receiver<Task>) {
    while let Ok(first) = tasks.recv() {
        let mut wanted = vec![first];
        while let Ok(task) = tasks.try_recv() {
            add(&mut wanted, task);
        }
        for Task {
            program, arguments, ..
        } in wanted
        {
            let mut command = Command::new(program);
            command.args(&arguments);
            match programs::run(&mut command, Duration::from_secs(10)) {
                Ok(done) if done.is_right() => {}
                Ok(done) => {
                    let problem = done.problem().unwrap_or("it failed");
                    tracing::warn!("{program} {}: {problem}", arguments.join(" "));
                }
                Err(e) => tracing::warn!("can't run {program}: {e}"),
            }
        }
    }
}

/// Listen to PipeWire, also if it only starts later.
pub fn listen(out: &UnboundedSender<Input>) {
    let mut wait = Duration::from_secs(1);
    loop {
        match watch(out) {
            Ok(true) => wait = Duration::from_secs(1),
            Ok(false) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                tracing::info!("there is no PipeWire: {e}");
                return;
            }
            Err(e) => tracing::warn!("can't listen to PipeWire: {e}"),
        }
        if out.send(Input::Sound(None)).is_err() {
            return;
        }
        std::thread::sleep(wait);
        wait = (wait * 2).min(Duration::from_secs(30));
    }
}

/// Returns whether it was there.
fn watch(out: &UnboundedSender<Input>) -> std::io::Result<bool> {
    let mut child = Command::new("pw-dump")
        .args(["--monitor", "--no-colors"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let stdout = child.stdout.take().expect("it is piped");
    let values = serde_json::Deserializer::from_reader(BufReader::new(stdout)).into_iter();
    let mut was_there = false;
    for value in values {
        match value {
            Ok(value) => {
                was_there = true;
                if out.send(Input::Sound(Some(value))).is_err() {
                    break;
                }
            }
            Err(e) => {
                tracing::warn!("can't read what PipeWire says: {e}");
                break;
            }
        }
    }
    let _ = child.kill();
    child.wait()?;
    Ok(was_there)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn shown(sound: &Sound, kind: &str) -> Vec<String> {
        let all = sound.objects().into_iter().filter(|(k, ..)| *k == kind);
        all.map(|(_, id, props)| format!("{id} {props:?}"))
            .collect()
    }

    #[test]
    fn devices() {
        let mut sound = Sound::default();
        assert!(sound.objects().is_empty());
        let sink = |volume: f64| {
            json!({"id": 31, "info": {
                "props": {"media.class": "Audio/Sink", "node.name": "a", "node.description": "Loud"},
                "params": {"Props": [{"channelVolumes": [volume, 0.0], "mute": false}, {}]}}})
        };
        let default = json!({"id": 37, "metadata": [
            {"key": "default.audio.sink", "value": {"name": "a"}}]});
        let other = json!({"id": 5, "info": {"props": {"media.class": "Video/Source"}}});
        sound.change(Some(json!([sink(1.0), default, other])));
        let all = shown(&sound, "audio-device");
        assert_eq!(all.len(), 1);
        assert!(
            all[0].contains("Loud") && all[0].contains("chosen") && all[0].contains("output"),
            "{all:?}"
        );
        // An eighth of the energy is half as loud.
        sound.change(Some(json!([sink(0.125)])));
        assert!(shown(&sound, "audio-device")[0].contains("\"0.5\""));
        sound.change(Some(json!([{"id": 31, "info": null}])));
        assert!(shown(&sound, "audio-device").is_empty());
        assert_eq!(shown(&sound, "audio-system").len(), 1);
        sound.change(None);
        assert!(sound.objects().is_empty());
    }

    fn node(id: u64, class: &str, name: &str) -> Value {
        json!({"id": id, "type": "PipeWire:Interface:Node", "info": {
            "props": {"media.class": class, "node.name": name, "object.serial": id + 1000,
                "application.name": name, "media.name": "Song",
                "application.process.binary": name}}})
    }

    fn port(id: u64, node: u64, direction: &str, channel: &str) -> Value {
        json!({"id": id, "type": "PipeWire:Interface:Port", "info": {
            "direction": direction,
            "props": {"node.id": node, "port.id": id % 10, "port.name": format!("p_{channel}"),
                "audio.channel": channel}}})
    }

    fn link(id: u64, from: u64, to: u64) -> Value {
        json!({"id": id, "type": "PipeWire:Interface:Link", "info": {
            "output-port-id": from, "input-port-id": to, "state": "active"}})
    }

    /// Two loudspeakers, a microphone with one channel, and an app that plays to the first loudspeaker
    fn studio() -> Sound {
        let mut sound = Sound::default();
        sound.change(Some(json!([
            node(1, "Audio/Sink", "speakers"),
            port(10, 1, "input", "FL"),
            port(11, 1, "input", "FR"),
            node(2, "Audio/Sink", "headset"),
            port(20, 2, "input", "FR"),
            port(21, 2, "input", "FL"),
            node(3, "Audio/Source", "mic"),
            port(30, 3, "output", "MONO"),
            node(4, "Stream/Output/Audio", "music"),
            port(40, 4, "output", "FL"),
            port(41, 4, "output", "FR"),
            node(5, "Stream/Input/Audio", "recorder"),
            port(50, 5, "input", "FL"),
            port(51, 5, "input", "FR"),
            link(70, 40, 10),
            link(71, 41, 11),
        ])));
        sound
    }

    fn commands(sound: &Sound, kind: &str, target: &str, props: &[Prop]) -> Vec<String> {
        let tasks = sound.plan(kind, target, props).into_iter();
        tasks
            .map(|t| format!("{} {}", t.program, t.arguments.join(" ")))
            .collect()
    }

    #[test]
    fn what_apps_use() {
        let mut sound = studio();
        let stream = |sound: &Sound| shown(sound, "audio-stream")[0].clone();
        let music = stream(&sound);
        assert!(
            music.contains("sound1") && music.contains("Song"),
            "{music}"
        );
        assert!(!music.contains("device-chosen"), "{music}");
        assert_eq!(shown(&sound, "audio-port").len(), 9);
        assert_eq!(shown(&sound, "audio-link").len(), 2);

        let device = |device: &str| [val("device", device)];
        assert_eq!(
            commands(&sound, "set", "sound4", &device("hardware:sound2")),
            ["pw-metadata -n default -- 4 target.object 1002 Spa:Id"]
        );
        assert_eq!(
            commands(&sound, "set", "sound4", &device("")),
            ["pw-metadata -n default -- 4 target.object -1 Spa:Id"]
        );
        // It can't play to a microphone, to itself, or to what isn't there.
        for wrong in ["sound3", "sound4", "sound99", "x"] {
            assert!(commands(&sound, "set", "sound4", &device(wrong)).is_empty());
        }
        let target = |value: Value| {
            json!([{"id": 37, "metadata": [
                {"subject": 4, "key": "target.object", "type": "Spa:Id", "value": value}]}])
        };
        sound.change(Some(target(json!("1002"))));
        let music = stream(&sound);
        assert!(
            music.contains("sound2") && music.contains("device-chosen"),
            "{music}"
        );
        sound.change(Some(target(json!(-1))));
        assert!(stream(&sound).contains("sound1"));
    }

    #[test]
    fn cables() {
        let mut sound = studio();
        let to = |id: &str| [val("to", id)];
        // Left is left, wherever the port is.
        assert_eq!(
            commands(&sound, "link", "sound4", &to("hardware:sound2")),
            ["pw-link -- 40 21", "pw-link -- 41 20"]
        );
        // They are connected already.
        assert!(commands(&sound, "link", "sound4", &to("sound1")).is_empty());
        assert_eq!(
            commands(&sound, "unlink", "sound4", &to("sound1")),
            ["pw-link -d -- 70", "pw-link -d -- 71"]
        );
        assert_eq!(
            commands(&sound, "link", "sound3", &to("sound5")),
            ["pw-link -- 30 50", "pw-link -- 30 51"]
        );
        assert_eq!(
            commands(&sound, "link", "port41", &to("port50")),
            ["pw-link -- 41 50"]
        );
        // Not from one that takes sound
        assert!(commands(&sound, "link", "port50", &to("port41")).is_empty());
        assert!(commands(&sound, "link", "sound4", &to("nothing")).is_empty());
        sound.change(Some(
            json!([{"id": 70, "info": null}, {"id": 1, "info": null}]),
        ));
        assert!(shown(&sound, "audio-link").is_empty());
    }

    #[test]
    fn ports_without_names_go_in_order() {
        let port = |number| Port {
            node: 1,
            is_out: true,
            number,
            channel: String::new(),
            name: String::new(),
            is_monitor: false,
        };
        let (a, b) = (port(0), port(1));
        let ins = [(5, &a), (6, &b)];
        assert_eq!(pairs(&[(1, &a), (2, &b)], &ins), [(1, 5), (2, 6)]);
        assert_eq!(pairs(&[(1, &a), (2, &b)], &ins[..1]), [(1, 5), (2, 5)]);
        assert!(pairs(&[], &ins).is_empty());
    }

    #[test]
    fn volumes_and_defaults() {
        let sound = studio();
        assert_eq!(
            commands(
                &sound,
                "set",
                "sound4",
                &[val("volume", "7"), val("muted", "true")]
            ),
            ["wpctl set-volume 4 1.50", "wpctl set-mute 4 1"]
        );
        let chosen = [val("chosen", "true")];
        assert_eq!(
            commands(&sound, "set", "sound2", &chosen),
            ["wpctl set-default 2"]
        );
        assert!(commands(&sound, "set", "sound4", &chosen).is_empty());
        assert!(commands(&sound, "set", "sound99", &chosen).is_empty());
        let mut wanted = sound.plan("set", "sound4", &[val("volume", "0.1")]);
        for volume in ["0.2", "0.3"] {
            for task in sound.plan("set", "sound4", &[val("volume", volume)]) {
                add(&mut wanted, task);
            }
        }
        assert_eq!(wanted.len(), 1);
        assert_eq!(wanted[0].arguments[2], "0.30");
    }

    #[test]
    fn what_nobody_needs_to_see() {
        let mut sound = Sound::default();
        let mut meter = node(6, "Stream/Input/Audio", "pavucontrol");
        meter["info"]["props"]["stream.monitor"] = json!("true");
        sound.change(Some(json!([
            node(7, "Stream/Input/Audio", meter::NAME),
            node(8, "Audio/Source/Internal", "raw"),
            meter,
        ])));
        assert!(shown(&sound, "audio-stream").is_empty());
        assert!(shown(&sound, "audio-device").is_empty());
        assert!(!sound.message("set", "backlight", &[]));
        assert!(sound.message("set", "sound99", &[]));
        assert_eq!(sound.level("sound99"), None);
    }
}
