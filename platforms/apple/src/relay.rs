//! Multiplex one local daemon across related controllers (e.g. Calendar
//! and Reminders). Project only service-owned data, never daemon UI or
//! instructions for other processes. The main thread serializes access.
use byo::{
    Command,
    emitter::Emitter,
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
                        Command::Response { seq, .. } => {
                            if let Some((to, original)) = self.pending.remove(seq) {
                                *seq = original;
                                send(to, &[cmd]);
                            }
                        }
                        Command::Upsert { kind, id, .. }
                        | Command::Patch { kind, id, .. }
                        | Command::Destroy { kind, id }
                            if matches!(
                                &**kind,
                                "contacts"
                                    | "address-book"
                                    | "calendar"
                                    | "calendars"
                                    | "reminder-list"
                                    | "mail"
                                    | "mail-account"
                                    | "mail-folder"
                                    | "weather"
                                    | "weather-place"
                                    | "dictionary"
                                    | "font-library"
                                    | "clipboard-history"
                                    | "conversation"
                                    | "messages"
                                    | "vault"
                                    | "vaults"
                                    | "backup"
                                    | "backup-place"
                                    | "backup-rule"
                                    | "backup-source"
                                    | "backup-offer"
                                    | "backup-recovery"
                                    | "backup-recovery-fixed"
                            ) =>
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
