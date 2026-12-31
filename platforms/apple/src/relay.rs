//! Multiplex one local daemon across related controllers (e.g. Calendar
//! and Reminders). Project only service-owned data, never daemon UI or
//! instructions for other processes. The main thread serializes access.
use byo::{
    Command, Prop,
    emitter::Emitter,
    protocol::PragmaKind,
    tree::{ObjectTree, map_to_props},
};
use byo_runtime::Frames;
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Default)]
pub struct Relay {
    input: Frames,
    clipboard: Option<crate::clipboard::Clipboard>,
    objects: ObjectTree,
    next: u64,
    pending: BTreeMap<u64, (u32, u64)>,
    /// What the service has put on the clipboard, and the request for it
    copied: Option<Copied>,
}

struct Copied {
    id: String,
    request: u64,
    is_secret: bool,
}

pub fn frame(commands: &[Command]) -> String {
    if commands.is_empty() {
        return String::new();
    }
    let mut out = Emitter::new(Vec::new());
    out.frame(|e| e.commands(commands))
        .expect("in-memory writer");
    String::from_utf8(out.into_inner()).expect("BYO text")
}

/// Which kinds of objects each service has. `build.py` reads the same file.
const PROVIDERS: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/providers.txt"));

fn service_of(kind: &str) -> Option<&'static str> {
    PROVIDERS
        .lines()
        .filter(|line| !line.starts_with('#'))
        .find_map(|line| {
            let mut words = line.split_whitespace();
            let service = words.next()?;
            words.any(|word| word == kind).then_some(service)
        })
}

/// The services that a controller wants something from, as it observes what
/// they have. The one that it is about comes first.
pub fn needed(commands: &[Command]) -> Vec<&'static str> {
    let mut found = Vec::new();
    for command in commands {
        if let Command::Pragma(PragmaKind::Observe(kinds)) = command {
            for service in kinds.iter().filter_map(|kind| service_of(kind)) {
                if !found.contains(&service) {
                    found.push(service);
                }
            }
        }
    }
    found
}

fn local(target: &str) -> Option<&str> {
    ["provider:", "backup:", "messages:"]
        .into_iter()
        .find_map(|prefix| target.strip_prefix(prefix))
}

pub fn request(c: &Command) -> bool {
    match c {
        Command::Request { targets, .. } => targets.len() == 1 && local(&targets[0]).is_some(),
        Command::Message { target, .. } => local(target).is_some(),
        _ => false,
    }
}

impl Relay {
    pub fn run(&mut self, client: u32, data: &[u8]) -> Value {
        // The host reserves the broadcast number for its private input.
        if client == u32::MAX {
            return self
                .clipboard
                .get_or_insert_with(Default::default)
                .native(data);
        }
        let mut extra = Vec::new();
        let mut results = vec![];
        let mut send = |to: u32, commands: &[Command]| {
            if !commands.is_empty() {
                results.push(json!({"client":to,"frame":frame(commands)}));
            }
        };
        if client != 0 && data.is_empty() {
            let snapshot = self
                .objects
                .values()
                .filter_map(|n| {
                    Some(Command::Upsert {
                        kind: n.kind.as_type()?.into(),
                        id: n.id.clone().into(),
                        props: map_to_props(&n.props),
                    })
                })
                .collect::<Vec<_>>();
            send(client, &snapshot);
        } else if client != 0 {
            Frames::default().feed(data, |batch| {
                if let Ok(mut batch) = batch {
                    batch.retain(request);
                    for cmd in &mut batch {
                        match cmd {
                            Command::Request { seq, targets, .. } => {
                                self.next += 1;
                                self.pending.insert(self.next, (client, *seq));
                                if self.pending.len() > 4096 {
                                    self.pending.pop_first();
                                }
                                *seq = self.next;
                                targets[0] = local(&targets[0]).unwrap().to_owned().into();
                            }
                            Command::Message { target, .. } => {
                                *target = local(target).unwrap().to_owned().into();
                            }
                            _ => {}
                        }
                    }
                    send(0, &batch);
                }
            });
        } else {
            self.input.feed(data, |batch| {
                let Ok(mut batch) = batch else { return };
                if let Some(clipboard) = &mut self.clipboard {
                    clipboard.daemon(&mut batch, &mut extra);
                }
                let mut changes = vec![];
                let mut tasks = vec![];
                for mut cmd in batch {
                    match &mut cmd {
                        Command::Upsert { kind, .. }
                        | Command::Patch { kind, .. }
                        | Command::Destroy { kind, .. }
                            if *kind == "task" =>
                        {
                            tasks.push(cmd)
                        }
                        // Services copy on their own, such as passwords, which the
                        // app never sees. The native pasteboard takes the text.
                        Command::Upsert { kind, id, props }
                            if *kind == "clipboard" && self.clipboard.is_none() =>
                        {
                            self.next += 1;
                            let id = id.to_string();
                            let props_of = [Prop::val("type", "text/plain")];
                            let mut out = Emitter::new(Vec::new());
                            out.frame(|e| e.request("paste", self.next, &id, &props_of))
                                .expect("in-memory writer");
                            let frame = String::from_utf8(out.into_inner()).expect("BYO text");
                            extra.push(json!({"client":0,"frame":frame}));
                            self.copied = Some(Copied {
                                id,
                                request: self.next,
                                is_secret: byo_kit::props::has(props, "secret"),
                            });
                        }
                        Command::Destroy { kind, id }
                            if *kind == "clipboard"
                                && self.copied.as_ref().is_some_and(|c| *id == *c.id) =>
                        {
                            self.copied = None;
                            extra.push(json!({"forget":true}));
                        }
                        Command::Response { seq, props, .. }
                            if self.copied.as_ref().is_some_and(|c| c.request == *seq) =>
                        {
                            if let Some(text) = byo_kit::props::get(props, "text") {
                                let is_secret = self.copied.as_ref().is_some_and(|c| c.is_secret);
                                extra.push(json!({"copied":{"text":text,"secret":is_secret}}));
                            }
                        }
                        Command::Response { seq, .. } => {
                            if let Some((to, original)) = self.pending.remove(seq) {
                                *seq = original;
                                send(to, &[cmd]);
                            }
                        }
                        Command::Upsert { kind, id, .. }
                        | Command::Patch { kind, id, .. }
                        | Command::Destroy { kind, id }
                            if service_of(kind).is_some() =>
                        {
                            let scope = match &**kind {
                                "conversation" | "messages" => "messages",
                                k if k.starts_with("backup") => "backup",
                                _ => "provider",
                            };
                            *id = format!("{scope}:{id}").into();
                            changes.push(cmd);
                        }
                        _ => {}
                    }
                }
                // The daemon owns the controls. Keep task IDs local and out of client snapshots.
                if !tasks.is_empty() {
                    extra.push(json!({"tasks":frame(&tasks)}));
                }
                self.objects.apply(&changes, str::to_owned, |_, _| ());
                send(u32::MAX, &changes);
            });
        }
        results.extend(extra);
        Value::Array(results)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn daemon_activity_is_local() {
        let mut relay = Relay::default();
        for command in [
            "+task copy title=Import",
            "@task copy progress=10",
            "-task copy",
        ] {
            let message = format!("\x1b_B{command}\x1b\\");
            assert_eq!(relay.run(2, message.as_bytes()), json!([]));
            let result = relay.run(0, message.as_bytes());
            assert_eq!(result.as_array().unwrap().len(), 1);
            assert!(result[0]["tasks"].as_str().unwrap().contains("task copy"));
            assert!(result[0].get("client").is_none());
            assert_eq!(relay.run(3, b""), json!([]));
        }
    }
    #[test]
    fn services_by_what_apps_observe() {
        let of = |text: &str| needed(&byo::parser::parse(text).unwrap());
        assert_eq!(of("#observe calendars,reminder-list"), ["calendar"]);
        assert_eq!(
            of("#observe opener #observe mail,contacts"),
            ["mail", "contacts"]
        );
        assert!(of("#observe opener,screen").is_empty());
    }
    #[test]
    fn passwords_reach_the_pasteboard_and_leave_it() {
        let mut relay = Relay::default();
        let asked = relay.run(0, b"\x1b_B+clipboard copied types=text/plain secret\x1b\\");
        assert_eq!(asked[0]["client"], 0);
        assert!(
            asked[0]["frame"]
                .as_str()
                .unwrap()
                .contains("?paste 1 copied")
        );
        let text = relay.run(0, b"\x1b_B.paste 1 text=pear\x1b\\");
        assert_eq!(text, json!([{"copied":{"text":"pear","secret":true}}]));
        let gone = relay.run(0, b"\x1b_B-clipboard copied\x1b\\");
        assert_eq!(gone, json!([{"forget":true}]));
    }
    #[test]
    fn concurrent_request_numbers_and_late_join() {
        let mut relay = Relay::default();
        relay.run(0, b"\x1b_B+calendars all version=1\x1b\\");
        assert!(
            relay.run(1, b"")[0]["frame"]
                .as_str()
                .unwrap()
                .contains("provider:all")
        );
        for client in [1, 2] {
            relay.run(client, b"\x1b_B?list 7 provider:all\x1b\\");
        }
        let reply = relay.run(0, b"\x1b_B.list 2 ok .list 1 ok\x1b\\");
        assert_eq!(reply[0]["client"], 2);
        assert_eq!(reply[1]["client"], 1);
        assert!(reply[0]["frame"].as_str().unwrap().contains(".list 7"));
    }
}
