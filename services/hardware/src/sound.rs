//! Loudspeakers, microphones, and what plays, from PipeWire.
//!
//! `pw-dump` tells about everything that changes, and `wpctl` changes it. They come with it and
//! with WirePlumber, and know better than we do how each device wants to be told.

use std::collections::{BTreeMap, HashMap};
use std::io::BufReader;
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use byo::Prop;
use byo_kit::out::{clean, flag, val};
use byo_kit::props::get;
use serde_json::Value;
use tokio::sync::mpsc::UnboundedSender;

use crate::Input;

#[derive(Debug, Default, Clone, PartialEq)]
struct Node {
    /// Such as `Audio/Sink`
    class: String,
    name: String,
    /// For people
    title: String,
    app: String,
    /// As people hear it: 1 is all of it
    volume: f64,
    is_muted: bool,
}

#[derive(Default)]
pub struct Sound {
    nodes: BTreeMap<u64, Node>,
    /// The names of those that are used if a program doesn't ask for one
    sink: String,
    source: String,
    /// What to do, for the thread that does it
    tasks: Option<Sender<(u64, &'static str, String)>>,
}

impl Sound {
    /// PipeWire has ended, or something about it is new.
    pub fn change(&mut self, objects: Option<Value>) {
        let Some(objects) = objects else {
            self.nodes.clear();
            return;
        };
        for object in objects.as_array().into_iter().flatten() {
            self.change_one(object);
        }
    }

    fn change_one(&mut self, object: &Value) {
        let Some(id) = object["id"].as_u64() else {
            return;
        };
        for entry in object["metadata"].as_array().into_iter().flatten() {
            let name = entry["value"]["name"].as_str().unwrap_or_default();
            match entry["key"].as_str() {
                Some("default.audio.sink") => name.clone_into(&mut self.sink),
                Some("default.audio.source") => name.clone_into(&mut self.source),
                _ => {}
            }
        }
        let Some(info) = object["info"].as_object() else {
            if object.get("info").is_some() {
                self.nodes.remove(&id);
            }
            return;
        };
        let props = info.get("props").unwrap_or(&Value::Null);
        let text = |name: &str| props[name].as_str().unwrap_or_default().to_owned();
        let class = text("media.class");
        if !self.nodes.contains_key(&id)
            && !["Audio/Sink", "Audio/Source", "Stream/Output/Audio"]
                .iter()
                .any(|c| class.starts_with(c))
        {
            return;
        }
        let node = self.nodes.entry(id).or_default();
        if !class.is_empty() {
            node.class = class;
            node.name = text("node.name");
            let titles = ["node.description", "node.nick", "node.name"];
            let titles = match node.class.starts_with("Stream") {
                true => ["application.name", "media.name", "node.name"],
                false => titles,
            };
            let title = titles.map(text).into_iter().find(|t| !t.is_empty());
            node.title = clean(&title.unwrap_or_default(), 200);
            node.app = clean(&text("application.process.binary"), 200);
        }
        let params = info.get("params").map(|p| &p["Props"]);
        for props in params.and_then(Value::as_array).into_iter().flatten() {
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

    pub fn objects(&self) -> Vec<(&'static str, String, Vec<Prop>)> {
        let objects = self.nodes.iter().map(|(id, node)| {
            let mut props = vec![val("name", node.title.as_str())];
            let is_stream = node.class.starts_with("Stream");
            if is_stream {
                props.push(val("app-id", node.app.as_str()));
            } else {
                let is_output = node.class.starts_with("Audio/Sink");
                let (direction, chosen) = match is_output {
                    true => ("output", &self.sink),
                    false => ("input", &self.source),
                };
                props.push(val("direction", direction));
                props.extend((*chosen == node.name).then(|| flag("chosen")));
            }
            props.push(val("volume", node.volume.to_string()));
            props.extend(node.is_muted.then(|| flag("muted")));
            let kind = if is_stream {
                "audio-stream"
            } else {
                "audio-device"
            };
            (kind, format!("sound{id}"), props)
        });
        objects.collect()
    }

    /// `.set` for one of them
    pub fn set(&mut self, id: u64, props: &[Prop]) {
        if !self.nodes.contains_key(&id) {
            return;
        }
        let tasks = self.tasks.get_or_insert_with(|| {
            let (sender, tasks) = channel();
            std::thread::spawn(move || work(&tasks));
            sender
        });
        let send = |what, value: String| drop(tasks.send((id, what, value)));
        if let Some(volume) = get(props, "volume").and_then(|v| v.parse::<f64>().ok()) {
            // Louder than this only breaks ears and loudspeakers.
            let volume = volume.clamp(0.0, 1.5);
            send("set-volume", format!("{volume:.2}"));
        }
        if let Some(muted) = get(props, "muted") {
            let muted = if muted == "true" { "1" } else { "0" };
            send("set-mute", muted.to_owned());
        }
        if get(props, "chosen") == Some("true") {
            send("set-default", String::new());
        }
    }
}

/// Do what was asked for. Of several that change the same thing, only the last one counts, as
/// when someone moves a slider.
fn work(tasks: &Receiver<(u64, &'static str, String)>) {
    while let Ok(first) = tasks.recv() {
        let mut wanted = HashMap::from([((first.0, first.1), first.2)]);
        while let Ok((id, what, value)) = tasks.try_recv() {
            wanted.insert((id, what), value);
        }
        for ((id, what), value) in wanted {
            let mut command = Command::new("wpctl");
            command.arg(what).arg(id.to_string());
            if !value.is_empty() {
                command.arg(value);
            }
            command.stdin(Stdio::null()).stdout(Stdio::null());
            match command.status() {
                Ok(status) if status.success() => {}
                Ok(status) => tracing::warn!("wpctl {what}: {status}"),
                Err(e) => tracing::warn!("can't run wpctl: {e}"),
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

    #[test]
    fn devices() {
        let mut sound = Sound::default();
        let sink = |volume: f64| {
            json!({"id": 31, "info": {
                "props": {"media.class": "Audio/Sink", "node.name": "a", "node.description": "Loud"},
                "params": {"Props": [{"channelVolumes": [volume, 0.0], "mute": false}, {}]}}})
        };
        let default = json!({"id": 37, "metadata": [
            {"key": "default.audio.sink", "value": {"name": "a"}}]});
        let other = json!({"id": 5, "info": {"props": {"media.class": "Video/Source"}}});
        sound.change(Some(json!([sink(1.0), default, other])));
        let shown = |s: &Sound| format!("{:?}", s.objects());
        assert_eq!(sound.objects().len(), 1);
        let all = shown(&sound);
        assert!(
            all.contains("Loud") && all.contains("chosen") && all.contains("output"),
            "{all}"
        );
        // An eighth of the energy is half as loud.
        sound.change(Some(json!([sink(0.125)])));
        assert!(shown(&sound).contains("\"0.5\""));
        sound.change(Some(json!([{"id": 31, "info": null}])));
        assert!(sound.objects().is_empty());
    }
}
