//! Subscribe to hardware objects without exposing a process list to
//! controllers that only need the chosen output device.
use byo::{Command, Prop, protocol::PragmaKind};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

type Object = (&'static str, String, Vec<Prop>);

#[derive(Default)]
pub struct Subscription {
    kinds: BTreeSet<String>,
    sent: BTreeMap<String, (&'static str, Vec<Prop>)>,
}

impl Subscription {
    pub fn observe(&mut self, commands: &[Command]) -> Option<bool> {
        let mut changed = false;
        for command in commands {
            let (add, kinds) = match command {
                Command::Pragma(PragmaKind::Observe(k)) => (true, k),
                Command::Pragma(PragmaKind::Unobserve(k)) => (false, k),
                #[cfg(target_os = "macos")]
                Command::Message {
                    kind,
                    target,
                    props,
                    ..
                } if kind.as_str() == "set" => {
                    if let Some(id) = target.strip_prefix("sound:")
                        && self
                            .sent
                            .get(id)
                            .is_some_and(|entry| entry.0 == "audio-device")
                        && self.kinds.contains("audio-device")
                    {
                        desktop().message("set", id, props);
                    }
                    continue;
                }
                _ => continue,
            };
            for kind in kinds {
                if matches!(&**kind, "audio-system" | "audio-device" | "audio-stream") {
                    changed |= if add {
                        self.kinds.insert(kind.to_string())
                    } else {
                        self.kinds.remove(&**kind)
                    };
                }
            }
        }
        changed.then_some(!self.kinds.is_empty())
    }

    pub fn publish(&mut self, source: &Value) -> Vec<u8> {
        let mut all: Vec<Object> = Vec::new();
        if !self.kinds.is_empty() {
            #[cfg(target_os = "macos")]
            {
                let _ = source;
                all = desktop().objects();
            }
            #[cfg(target_os = "ios")]
            {
                use byo_kit::out::{clean, flag, val};
                all.push((
                    "audio-system",
                    "audio".into(),
                    vec![val("name", "Core Audio"), flag("streams")],
                ));
                for entry in source.as_array().into_iter().flatten() {
                    let (Some(id), Some(name)) = (entry["id"].as_str(), entry["name"].as_str())
                    else {
                        continue;
                    };
                    let stream = id.starts_with("player");
                    let direction = if entry["input"] == true {
                        "input"
                    } else {
                        "output"
                    };
                    let volume = entry["volume"].as_f64().unwrap_or(1.).clamp(0., 1.);
                    let mut props = vec![
                        val("name", clean(name, 200)),
                        val("direction", direction),
                        val("volume", format!("{volume:.3}")),
                    ];
                    if entry["muted"] == true {
                        props.push(flag("muted"))
                    }
                    if stream {
                        if let Some(app) = entry["app"].as_str() {
                            props.push(val("app-id", clean(app, 200)))
                        }
                    } else {
                        props.extend([flag("fixed"), flag("chosen")]);
                    }
                    all.push((
                        if stream {
                            "audio-stream"
                        } else {
                            "audio-device"
                        },
                        id.into(),
                        props,
                    ));
                }
            }
        }
        self.diff(all)
    }

    fn diff(&mut self, all: Vec<Object>) -> Vec<u8> {
        crate::hardware::diff("sound", &self.kinds, &mut self.sent, all)
    }
}

// One Core Audio monitor per process. The hardware service owns device
// discovery, process visibility, writable properties and the order queue.
#[cfg(target_os = "macos")]
fn desktop() -> std::sync::MutexGuard<'static, crate::sound::Sound> {
    use crate::{Input, sound};
    use std::sync::{Mutex, OnceLock};
    static SERVICE: OnceLock<Mutex<sound::Sound>> = OnceLock::new();
    SERVICE
        .get_or_init(|| {
            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
            std::thread::spawn(move || sound::listen(&tx));
            std::thread::spawn(move || {
                while let Some(Input::Sound(news)) = rx.blocking_recv() {
                    desktop().change(news);
                }
            });
            Mutex::new(sound::Sound::default())
        })
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn watch_only_requested_types_and_withdraw() {
        let mut client = Subscription::default();
        let observe =
            byo::parser::parse_bytes(b"#observe audio-device,window-info".to_vec().into()).unwrap();
        assert_eq!(client.observe(&observe), Some(true));
        let objects = vec![
            (
                "audio-device",
                "speaker".into(),
                vec![Prop::val("name", "A B")],
            ),
            ("audio-stream", "app".into(), vec![]),
        ];
        let first = String::from_utf8(client.diff(objects.clone())).unwrap();
        assert!(first.contains("+audio-device sound:speaker") && !first.contains("audio-stream"));
        assert!(client.diff(objects).is_empty());
        let stop = byo::parser::parse_bytes(b"#unobserve audio-device".to_vec().into()).unwrap();
        assert_eq!(client.observe(&stop), Some(false));
        assert!(
            String::from_utf8(client.diff(vec![]))
                .unwrap()
                .contains("-audio-device sound:speaker")
        );
    }
}
