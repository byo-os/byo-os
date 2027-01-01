//! What processes want to find again after a crash.
//!
//! `+state` objects aren't part of the tree, and nobody else gets to see them. When a
//! process has crashed, its successor gets them before anything else.

use std::collections::HashMap;

use indexmap::IndexMap;

use byo::protocol::Command;
use byo::tree::{PropValue, map_to_props, props_to_map};

use crate::state::{Props, apply_patch};

/// The type of these objects.
pub const STATE: &str = "state";

/// How much a client may save, in bytes.
const MAX_SIZE: usize = 16 << 20;

/// The saved objects of each client, by its name.
#[derive(Default)]
pub struct Saved(HashMap<String, IndexMap<String, Props>>);

fn text(value: &PropValue) -> Option<&str> {
    match value {
        PropValue::Str(text) => Some(text),
        PropValue::Flag | PropValue::Refer(_) => None,
    }
}

fn size(id: &str, props: &Props) -> usize {
    let value = |v: &PropValue| match v {
        PropValue::Str(text) | PropValue::Refer(text) => text.len(),
        PropValue::Flag => 0,
    };
    id.len() + props.iter().map(|(k, v)| k.len() + value(v)).sum::<usize>()
}

impl Saved {
    /// Take the commands for `state` objects out of `commands`, and do what they say.
    pub fn take(&mut self, client: &str, commands: &mut Vec<Command>) {
        let is_state = |cmd: &Command| {
            matches!(cmd,
                Command::Upsert { kind, .. }
                | Command::Patch { kind, .. }
                | Command::Destroy { kind, .. } if kind == STATE)
        };
        if !commands.iter().any(is_state) {
            return;
        }
        // They have no children, so a block after one is ignored.
        let mut depth = 0;
        let mut after_state = false;
        for cmd in std::mem::take(commands) {
            match cmd {
                Command::Push { .. } if after_state || depth > 0 => depth += 1,
                Command::Pop if depth > 0 => depth -= 1,
                _ if depth > 0 => {}
                cmd if is_state(&cmd) => {
                    after_state = true;
                    self.change(client, cmd);
                    continue;
                }
                cmd => commands.push(cmd),
            }
            after_state = false;
        }
    }

    fn change(&mut self, client: &str, command: Command) {
        let objects = self.0.entry(client.to_owned()).or_default();
        let (id, props) = match command {
            Command::Upsert { id, props, .. } => (id, props_to_map(&props)),
            Command::Patch { id, props, .. } => {
                let Some(mut old) = objects.get(id.as_ref()).cloned() else {
                    return;
                };
                apply_patch(&mut old, &props);
                (id, old)
            }
            Command::Destroy { id, .. } => {
                objects.shift_remove(id.as_ref());
                return;
            }
            _ => return,
        };
        let others = objects.iter().filter(|(i, _)| *i != id.as_ref());
        let total: usize = others.map(|(i, p)| size(i, p)).sum();
        if total + size(&id, &props) > MAX_SIZE {
            tracing::warn!("{client} saves too much, ignoring state '{id}'");
            // What is old would be wrong.
            objects.shift_remove(id.as_ref());
            return;
        }
        objects.insert(id.to_string(), props);
    }

    /// The commands that give a client back what it has saved, except for what is `for`
    /// an object that doesn't exist any more.
    pub fn restore(&mut self, client: &str, exists: impl Fn(&str) -> bool) -> Vec<Command> {
        let Some(objects) = self.0.get_mut(client) else {
            return Vec::new();
        };
        objects.retain(|_, props| {
            let subject = props.get("for").and_then(text);
            subject.is_none_or(&exists)
        });
        let command = |(id, props): (&String, &Props)| Command::Upsert {
            kind: STATE.into(),
            id: id.as_str().into(),
            props: map_to_props(props),
        };
        objects.iter().map(command).collect()
    }

    pub fn forget(&mut self, client: &str) {
        self.0.remove(client);
    }
}
