//! What plays on other devices, as an ordinary `media-player` here that says which device it is from.

use std::collections::BTreeMap;

use byo::Prop;
use byo_kit::out::val;
use byo_kit::props::number;

use crate::cx::{Cx, Device, Feature, line};
use crate::notifications::icon;
use crate::objects::{Object, difference};

const MOST: usize = 10;

/// What one can ask a player there to do. It doesn't open its window, as nobody would see it.
const CONTROLS: [&str; 6] = ["play", "pause", "play-pause", "stop", "next", "previous"];
const ABILITIES: [&str; 5] = ["play", "pause", "next", "previous", "seek"];

/// Longer than anything that plays, in milliseconds
const LONGEST: f64 = 1e10;

#[derive(Debug)]
struct Player {
    id: String,
    props: Vec<Prop>,
}

#[derive(Debug, Default)]
pub struct Players {
    all: BTreeMap<(Device, String), Player>,
}

fn props(object: &Object, device: &str) -> Vec<Prop> {
    let mut props = vec![val("from-device", device)];
    for name in ["app", "title", "artist", "album"] {
        let text = line(object.text(name), 200);
        props.extend((!text.is_empty()).then(|| val(name, text)));
    }
    let app_id = object.text("app-id");
    let is_id = |c: char| c.is_ascii_alphanumeric() || "._-".contains(c);
    if (1..=128).contains(&app_id.len()) && app_id.chars().all(is_id) {
        props.push(val("app-id", app_id));
    }
    props.extend(icon(object.text("icon")).map(|i| val("icon", i)));
    let status = object.text("status");
    let known = ["playing", "paused", "stopped"].contains(&status);
    props.push(val("status", if known { status } else { "stopped" }));
    for (name, most) in [
        ("duration", LONGEST),
        ("position", LONGEST),
        ("rate", 16.0),
        ("volume", 1.0),
    ] {
        let value = object.number(name).filter(|n| (0.0..=most).contains(n));
        props.extend(value.map(|n| val(name, n.to_string())));
    }
    let can = object
        .text("can")
        .split(' ')
        .filter(|c| ABILITIES.contains(c));
    props.push(val("can", can.collect::<Vec<_>>().join(" ")));
    props
}

impl Players {
    pub fn there(&mut self, device: &str, cx: &mut Cx) {
        let name = cx.name(device);
        let far = cx.far(device, Feature::Media);
        let all = far.map(|f| f.of("media-player")).unwrap_or_default();
        // One that is only shown there is from another device, which we ask ourselves.
        let own = all.into_iter().filter(|(_, o)| !o.has("from-device"));
        let own = own.take(MOST).map(|(id, o)| (id.clone(), props(o, &name)));
        let own: BTreeMap<String, Vec<Prop>> = own.collect();
        self.all.retain(|(d, id), player| {
            let is_kept = d != device || own.contains_key(id);
            if !is_kept {
                cx.here.remove("media-player", &player.id);
            }
            is_kept
        });
        for (id, props) in own {
            let key = (device.to_owned(), id);
            match self.all.get_mut(&key) {
                Some(player) => {
                    let mut changed = difference(&player.props, &props);
                    if changed.is_empty() {
                        continue;
                    }
                    // A position counts from when it is sent, so it always is.
                    let position = props.iter().find(|p| p.key() == "position");
                    if !changed.iter().any(|p| p.key() == "position") {
                        changed.extend(position.cloned());
                    }
                    cx.here.patch("media-player", &player.id, &changed);
                    player.props = props;
                }
                None => {
                    let id = format!("m{}", cx.number());
                    cx.here.put("media-player", &id, &props);
                    self.all.insert(key, Player { id, props });
                }
            }
        }
    }

    pub fn closed(&mut self, device: &str, cx: &mut Cx) {
        self.there(device, cx);
    }

    /// `None` if it isn't about one of ours.
    pub fn event(&mut self, kind: &str, id: &str, props: &[Prop], cx: &mut Cx) -> Option<bool> {
        let ((device, there), _) = self.all.iter().find(|(_, p)| p.id == id)?;
        let more = match kind {
            "seek" => vec![(
                "position",
                number(props, "position").filter(|p| (0.0..=LONGEST).contains(p))?,
            )],
            "set-volume" => vec![("volume", number(props, "volume")?.clamp(0.0, 1.0))],
            _ if CONTROLS.contains(&kind) => Vec::new(),
            _ => return Some(false),
        };
        let more: Vec<Prop> = more
            .into_iter()
            .map(|(name, n)| val(name, n.to_string()))
            .collect();
        Some(cx.event_there(device, Feature::Media, kind, there, &more))
    }
}
