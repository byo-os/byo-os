//! A settings subscription belongs to one controller, even when two
//! controllers use the same local object name. The daemon owns the TOML
//! files, type inference, validation, fallbacks and cross-client changes.
use crate::relay::frame;
use byo::{
    Command, Prop,
    protocol::PragmaKind,
    tree::{ObjectTree, map_to_props},
};
use byo_kit::props::{get, has, number};
use byo_runtime::Frames;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

fn catalogue(kind: &str) -> bool {
    matches!(kind, "settings" | "settings-domain")
}

#[derive(Default)]
pub struct Subscriptions(BTreeSet<String>);

impl Subscriptions {
    // Keep setting declarations in the host tree too, for introspection.
    // Requests claimed here must never receive a second reply from the UI.
    pub fn split(&mut self, commands: &mut Vec<Command>) -> String {
        let mut outbound = Vec::new();
        commands.retain(|cmd| {
            let (send, keep) = match cmd {
                Command::Upsert { kind, id, .. } if kind == "setting" => {
                    self.0.insert(id.to_string());
                    (true, true)
                }
                Command::Patch { kind, .. } if kind == "setting" => (true, true),
                Command::Destroy { kind, id } if kind == "setting" => {
                    self.0.remove(&**id);
                    (true, true)
                }
                Command::Message { kind, target, .. }
                    if kind.as_str() == "set" && target == "host:look" =>
                {
                    (true, false)
                }
                Command::Message { kind, target, .. }
                    if matches!(kind.as_str(), "set" | "unset") && self.0.contains(&**target) =>
                {
                    (true, false)
                }
                Command::Request { targets, .. }
                    if targets.len() == 1 && targets[0] == "settings:all" =>
                {
                    (true, false)
                }
                Command::Pragma(PragmaKind::Observe(kinds) | PragmaKind::Unobserve(kinds))
                    if kinds.iter().any(|k| catalogue(k)) =>
                {
                    (true, true)
                }
                _ => (false, true),
            };
            if send {
                outbound.push(cmd.clone());
            }
            keep
        });
        frame(&outbound)
    }
}

#[derive(Default)]
pub struct Settings {
    input: Frames,
    look: Vec<Prop>,
    objects: ObjectTree,
    // Names are chosen by the host. Only route a daemon change when a
    // matching subscription is still live.
    names: BTreeMap<String, (u32, String)>,
    observers: BTreeMap<u32, BTreeSet<String>>,
    next: u64,
    pending: BTreeMap<u64, (u32, u64)>,
}

impl Settings {
    pub fn run(&mut self, client: u32, app: &str, data: &[u8]) -> Value {
        let mut results = vec![];
        let mut appearance = None;
        let mut quiet = None;
        let mut navigation = None;
        let mut speech = serde_json::Map::new();
        let mut browser = serde_json::Map::new();
        let mut send = |to: u32, commands: &[Command]| {
            if !commands.is_empty() {
                let mut transfer = json!({"client":to,"frame":frame(commands)});
                if let [
                    Command::Event {
                        kind, id, props, ..
                    },
                ] = commands
                    && kind.as_str() == "change"
                    && id.starts_with("set-")
                {
                    transfer["setting"] = json!(id.to_string());
                    transfer["value"] = json!(get(props, "value"));
                }
                results.push(transfer);
            }
        };
        if client == 0 {
            self.input.feed(data, |batch| {
                let Ok(batch) = batch else { return };
                for mut cmd in batch {
                    if let Command::Upsert { kind, props, .. } = &cmd
                        && kind == "settings-domain"
                        && get(props, "name") == Some("appearance")
                    {
                        send(
                            0,
                            &byo::parser::parse("?read 0 settings:all domain=appearance").unwrap(),
                        );
                    }
                    match &mut cmd {
                        Command::Upsert { kind, props, .. } if kind == "appearance" => {
                            self.look.clone_from(props);
                        }
                        // The service has a built-in dark fallback. Ask for the
                        // user's own layer, including when they explicitly choose
                        // that same dark value. Client request IDs start at 1.
                        Command::Response { seq: 0, props, .. } => {
                            let own = get(props, "own")
                                .and_then(|text| text.parse::<toml_edit::DocumentMut>().ok());
                            let chosen = |name: &str| own.as_ref()?.get(name)?.as_str();
                            let snapshot = |scheme: &str| {
                                let mut props = self.look.clone();
                                props.retain(|p| p.key() != "color-scheme");
                                props.push(Prop::val("color-scheme", scheme));
                                frame(&[Command::Upsert {
                                    kind: "appearance".into(),
                                    id: "host:look".into(),
                                    props,
                                }])
                            };
                            appearance = Some(json!({
                                "scheme": chosen("color-scheme"),
                                "accent": chosen("accent"),
                                "scale": number(&self.look, "text-scale").unwrap_or(1.0).clamp(0.8, 1.6),
                                "contrast": get(&self.look, "contrast") == Some("high"),
                                "reduceMotion": has(&self.look, "reduced-motion"),
                                "light": snapshot("light"),
                                "dark": snapshot("dark")
                            }));
                        }
                        Command::Response { seq, .. } => {
                            if let Some((to, original)) = self.pending.remove(seq) {
                                *seq = original;
                                send(to, &[cmd]);
                            }
                        }
                        Command::Event { kind, id, props, .. } if kind.as_str() == "change" => {
                            if id == "native-navigation-tabs" {
                                navigation = get(props,"value").map(str::to_owned);
                            }
                            if id == "native-notifications-quiet" {
                                quiet = Some(get(props,"value") == Some("true"));
                            }
                            if let Some(key @ ("voice" | "rate" | "controls")) = id.strip_prefix("native-speech-")
                                && let Some(value) = get(props, "value")
                            {
                                speech.insert(key.to_owned(), json!(value));
                            }
                            if let Some(key @ ("start" | "start-page" | "search")) = id.strip_prefix("native-browser-")
                                && let Some(value) = get(props, "value")
                            {
                                browser.insert(key.to_owned(), json!(value));
                            }
                            if let Some((to, name)) = self.names.get(&**id) {
                                *id = name.clone().into();
                                send(*to, &[cmd]);
                            }
                        }
                        Command::Upsert { kind, id, .. }
                        | Command::Patch { kind, id, .. }
                        | Command::Destroy { kind, id }
                            if catalogue(kind) =>
                        {
                            let name = kind.to_string();
                            *id = format!("settings:{id}").into();
                            let change = [cmd];
                            self.objects.apply(&change, str::to_owned, |_, _| ());
                            for (to, types) in &self.observers {
                                if types.contains(&name) {
                                    send(*to, &change);
                                }
                            }
                        }
                        _ => {}
                    }
                }
            });
        } else if app.is_empty() {
            self.observers.remove(&client);
            self.pending.retain(|_, (owner, _)| *owner != client);
            let mut removed = vec![];
            self.names.retain(|id, (owner, _)| {
                if *owner != client {
                    return true;
                }
                removed.push(Command::Destroy {
                    kind: "setting".into(),
                    id: id.clone().into(),
                });
                false
            });
            send(0, &removed);
        } else {
            let scope = |id: &str| format!("{app}:s{client}-{id}");
            Frames::default().feed(data, |batch| {
                let Ok(batch) = batch else { return };
                let mut routed = vec![];
                for mut cmd in batch {
                    match &mut cmd {
                        Command::Pragma(PragmaKind::Observe(kinds)) => {
                            let watching = self.observers.entry(client).or_default();
                            for kind in kinds.iter().filter(|k| catalogue(k)) {
                                if !watching.insert(kind.to_string()) {
                                    continue;
                                }
                                let snapshot = self
                                    .objects
                                    .objects_of_type(kind)
                                    .iter()
                                    .map(|n| Command::Upsert {
                                        kind: kind.clone(),
                                        id: n.id.clone().into(),
                                        props: map_to_props(&n.props),
                                    })
                                    .collect::<Vec<_>>();
                                send(client, &snapshot);
                            }
                            continue;
                        }
                        Command::Pragma(PragmaKind::Unobserve(kinds)) => {
                            if let Some(watching) = self.observers.get_mut(&client) {
                                for k in kinds {
                                    watching.remove(&**k);
                                }
                            }
                            continue;
                        }
                        Command::Upsert { kind, id, .. } if kind == "setting" => {
                            let scoped = scope(id);
                            self.names.insert(scoped.clone(), (client, id.to_string()));
                            *id = scoped.into();
                        }
                        Command::Patch { kind, id, .. } if kind == "setting" => {
                            *id = scope(id).into()
                        }
                        Command::Destroy { kind, id } if kind == "setting" => {
                            *id = scope(id).into();
                            self.names.remove(&**id);
                        }
                        Command::Message { kind, target, .. }
                            if kind.as_str() == "set" && target == "host:look" =>
                        {
                            *target = "settings:look".into();
                        }
                        Command::Message { kind, target, .. }
                            if matches!(kind.as_str(), "set" | "unset") =>
                        {
                            *target = scope(target).into();
                            if !self.names.contains_key(&**target) {
                                continue;
                            }
                        }
                        Command::Request { targets, seq, .. }
                            if targets.len() == 1 && targets[0] == "settings:all" =>
                        {
                            self.next += 1;
                            self.pending.insert(self.next, (client, *seq));
                            if self.pending.len() > 4096 {
                                self.pending.pop_first();
                            }
                            *seq = self.next;
                        }
                        _ => continue,
                    }
                    routed.push(cmd);
                }
                send(0, &routed);
            });
        }
        if let Some(value) = quiet {
            results.push(json!({"quiet":value}));
        }
        if let Some(look) = appearance {
            results.push(json!({"appearance":look}));
        }
        if let Some(value) = navigation {
            results.push(json!({"navigationTabs":value}));
        }
        if !browser.is_empty() {
            results.push(json!({"browser":browser}));
        }
        if !speech.is_empty() {
            results.push(json!({"speech":speech}));
        }
        Value::Array(results)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn route(settings: &mut Settings, id: u32, line: &str) -> Value {
        let bytes = format!("\x1b_B{line}\x1b\\");
        settings.run(id, "editor", bytes.as_bytes())
    }
    #[test]
    fn settings_are_private_to_the_subscriber() {
        let mut service = Settings::default();
        for id in [1, 2] {
            let out = route(
                &mut service,
                id,
                "+setting theme key=theme .set theme value=blue",
            );
            let text = out[0]["frame"].as_str().unwrap();
            assert_eq!(text.matches(&format!("editor:s{id}-theme")).count(), 2);
        }
        let out = route(
            &mut service,
            0,
            "!change 0 editor:s2-theme value=blue !change 1 editor:s1-theme unset",
        );
        assert_eq!(out[0]["client"], 2);
        assert_eq!(out[1]["client"], 1);
        assert!(
            out[0]["frame"]
                .as_str()
                .unwrap()
                .contains("0 theme value=blue")
        );
        let close = service.run(2, "", &[]);
        assert!(
            close[0]["frame"]
                .as_str()
                .unwrap()
                .contains("-setting editor:s2-theme")
        );
        assert_eq!(
            route(&mut service, 0, "!change 2 editor:s2-theme value=red"),
            json!([])
        );
    }
    #[test]
    fn navigation_overrides_only_come_from_settings() {
        let mut service = Settings::default();
        let frame = r#"!change 0 native-navigation-tabs value="pages org.byo.Reminders=tabs""#;
        assert_eq!(route(&mut service, 4, frame), json!([]));
        assert_eq!(
            route(&mut service, 0, frame),
            json!([{"navigationTabs":"pages org.byo.Reminders=tabs"}])
        );
    }

    #[test]
    fn browser_settings_are_only_accepted_from_the_service() {
        let mut service = Settings::default();
        let frame = "!change 0 native-browser-start value=before !change 1 native-browser-search value=Ecosia";
        assert_eq!(route(&mut service, 4, frame), json!([]));
        assert_eq!(
            route(&mut service, 0, frame),
            json!([{"browser":{"start":"before","search":"Ecosia"}}])
        );
    }

    #[test]
    fn native_speech_preferences_only_come_from_the_settings_daemon() {
        let mut service = Settings::default();
        let frame = "!change 0 native-speech-rate value=1.5 !change 1 native-speech-voice value=auto !change 2 native-speech-extra value=other";
        assert_eq!(
            route(&mut service, 0, frame),
            json!([{"speech":{"rate":"1.5","voice":"auto"}}])
        );
        assert_eq!(route(&mut service, 3, frame), json!([]));
    }

    #[test]
    fn domains_and_overlapping_reads() {
        let mut service = Settings::default();
        let init = "+settings all +settings-domain d name=demo version=0 +shortcut private";
        assert_eq!(route(&mut service, 0, init), json!([]));
        let snapshot = route(&mut service, 1, "#observe settings,settings-domain");
        assert_eq!(snapshot.as_array().unwrap().len(), 2);
        assert!(
            snapshot[0]["frame"]
                .as_str()
                .unwrap()
                .contains("+settings settings:all")
        );
        let update = route(&mut service, 0, "+settings-domain d name=demo version=1");
        assert_eq!(update[0]["client"], 1);
        for id in [1, 2] {
            route(&mut service, id, "?read 5 settings:all domain=demo");
        }
        let out = route(&mut service, 0, ".read 2 own=second .read 1 own=first");
        assert_eq!(out[0]["client"], 2);
        assert_eq!(out[1]["client"], 1);
        assert!(
            out[0]["frame"]
                .as_str()
                .unwrap()
                .contains(".read 5 own=second")
        );
    }
    #[test]
    fn native_appearance_defaults_and_explicit_dark() {
        let mut service = Settings::default();
        let mut batch = byo::parser::parse(".set host:look color-scheme=dark").unwrap();
        let frame = Subscriptions::default().split(&mut batch);
        assert!(batch.is_empty());
        let sent = service.run(1, "preferences", frame.as_bytes());
        assert!(
            sent[0]["frame"]
                .as_str()
                .unwrap()
                .contains(".set settings:look")
        );
        let read = route(
            &mut service,
            0,
            "+appearance look color-scheme=dark reduced-motion +settings-domain a name=appearance version=0",
        );
        assert!(read[0]["frame"].as_str().unwrap().contains("?read 0"));
        let auto = route(&mut service, 0, ".read 0");
        assert!(auto[0]["appearance"]["scheme"].is_null());
        assert!(
            auto[0]["appearance"]["light"]
                .as_str()
                .unwrap()
                .contains("reduced-motion color-scheme=light")
        );
        let dark = route(&mut service, 0, r##".read 0 own='color-scheme = "dark"'"##);
        assert_eq!(dark[0]["appearance"]["scheme"], "dark");
        assert_eq!(dark[0]["appearance"]["reduceMotion"], true);
        assert_eq!(dark[0]["appearance"]["scale"], 1.0);
    }

    #[test]
    fn accessibility_tracks_updates_and_removal() {
        let mut service = Settings::default();
        for (props, scale, enabled) in [
            ("text-scale=1.3 contrast=high reduced-motion", 1.3, true),
            ("text-scale=NaN", 1.0, false),
            ("text-scale=-1", 0.8, false),
            ("text-scale=100", 1.6, false),
            ("", 1.0, false),
        ] {
            route(&mut service, 0, &format!("+appearance look {props}"));
            let reply = route(&mut service, 0, ".read 0");
            let look = &reply[0]["appearance"];
            assert_eq!(look["scale"], scale);
            assert_eq!(look["contrast"], enabled);
            assert_eq!(look["reduceMotion"], enabled);
        }
    }

    #[test]
    fn leaves_ordinary_messages_alone() {
        let mut wishes = Subscriptions::default();
        let mut batch=byo::parser::parse("+setting font key=font .set font value=Mono .set control value=12 ?read 2 settings:all domain=demo").unwrap();
        let send = wishes.split(&mut batch);
        assert!(send.contains(".set font"));
        assert!(!send.contains(".set control"));
        assert!(send.contains("?read 2"));
        assert_eq!(batch.len(), 2);
    }
}
