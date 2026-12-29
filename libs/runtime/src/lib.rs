//! Single-application BYO host. The caller owns the event loop and all platform handles.
//! See the counter example for both directions of the protocol.

use std::collections::HashMap;

use byo::lexer::ParseError;
use byo::parser::parse_bytes;
use byo::scanner::{Handler, Scanner};
use byo::tree::{ObjectState, ObjectTree};
use byo::{Command, EventKind, Prop};

#[cfg(feature = "layout")]
pub mod layout;

/// Decode arbitrary chunks from a pipe or embedded writer. Each complete BYO
/// frame gets its own result, so a bad payload cannot swallow the next batch.
#[derive(Default)]
pub struct Frames(Scanner);

impl Frames {
    pub fn feed(&mut self, bytes: &[u8], receive: impl FnMut(Result<Vec<Command>, ParseError>)) {
        struct Reader<F>(F);
        impl<F: FnMut(Result<Vec<Command>, ParseError>)> Handler for Reader<F> {
            fn on_byo(&mut self, payload: &[u8]) {
                (self.0)(parse_bytes(payload.to_vec().into()));
            }
        }
        self.0.feed(bytes, &mut Reader(receive));
    }
}

/// A backend should reconcile these IDs against the final tree as a unit.
/// Lists have no ordering. Follow each parent's children for display order.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Changes {
    /// New or changed objects, including parents whose child order changed.
    pub changed: Vec<String>,
    pub removed: Vec<String>,
}

/// Preserve semantic objects such as buttons before any daemon expansion.
#[derive(Default)]
pub struct Runtime {
    tree: ObjectTree,
    previous: HashMap<String, ObjectState>,
    sequence: u64,
}

impl Runtime {
    pub fn tree(&self) -> &ObjectTree {
        &self.tree
    }

    /// Apply a complete batch. The host can dispatch non-tree commands
    /// separately using the same input slice. Repeated writes coalesce.
    pub fn apply(&mut self, commands: &[Command]) -> Changes {
        self.tree.apply(commands, str::to_owned, |_, _| ());
        let mut changes = Changes::default();
        self.previous.retain(|id, _| {
            let present = self.tree.get(id).is_some();
            if !present {
                changes.removed.push(id.clone());
            }
            present
        });
        for node in self.tree.values() {
            if self.previous.get(&node.id).is_some_and(|old| {
                old.kind == node.kind
                    && old.props == node.props
                    && old.parent == node.parent
                    && old.children == node.children
            }) {
                continue;
            }
            changes.changed.push(node.id.clone());
            self.previous.insert(node.id.clone(), node.clone());
        }
        changes
    }

    /// Return a typed event for embedded delivery or framing with Emitter::commands.
    /// Ignore callbacks for objects that have already disappeared.
    pub fn event(&mut self, id: &str, kind: EventKind, props: Vec<Prop>) -> Option<Command> {
        let target = self.tree.get(&id.to_owned())?;
        target.kind.as_type()?;
        self.sequence += 1;
        Some(Command::Event {
            kind,
            seq: self.sequence,
            id: id.into(),
            props,
        })
    }
}
