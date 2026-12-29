//! The browser side of a single BYO application. The host passes the JSON
//! returned by apply to the DOM renderer and returns numeric control handles.
use std::collections::HashMap;

use byo::{Command, EventKind, tree::PropValue};
use byo_runtime::Runtime;
use serde_json::{Value, json};

#[derive(Default)]
pub struct Web {
    runtime: Runtime,
    handles: HashMap<String, u32>,
    next: u32,
}

impl Web {
    /// Project the final state of each changed object once per batch.
    pub fn apply(&mut self, commands: &[Command]) -> String {
        let delta = self.runtime.apply(commands);
        for id in &delta.removed {
            self.handles.remove(id);
        }
        let mut nodes = Vec::with_capacity(delta.changed.len());
        for id in delta.changed {
            let node = self.runtime.tree().get(&id).unwrap();
            let kind = node.kind.as_type().unwrap_or("view");
            let handle = if kind == "button"
                || (kind == "app-window" && node.props.contains_key("parent"))
            {
                Some(*self.handles.entry(id.clone()).or_insert_with(|| {
                    self.next = self.next.checked_add(1).expect("control handle exhausted");
                    self.next
                }))
            } else {
                self.handles.remove(&id);
                None
            };
            let props: Value = node
                .props
                .iter()
                .map(|(key, value)| {
                    let value = match value {
                        PropValue::Flag => Value::Bool(true),
                        PropValue::Str(s) => Value::String(s.clone()),
                    };
                    (key.clone(), value)
                })
                .collect();
            nodes.push(json!({
                "id": id, "kind": kind, "props": props, "handle": handle,
                "children": node.children, "parent": node.parent,
            }));
        }
        json!({"nodes": nodes, "removed": delta.removed}).to_string()
    }

    /// Translate a browser dialog cancellation to the window close request.
    pub fn close(&mut self, handle: u32) -> Option<Command> {
        let (id, _) = self.handles.iter().find(|(_, value)| **value == handle)?;
        let node = self.runtime.tree().get(id)?;
        if node.kind.as_type() != Some("app-window")
            || node.props.get("closable") == Some(&PropValue::Str("false".into()))
        {
            return None;
        }
        self.runtime
            .event(id, EventKind::Other("close".into()), vec![])
    }

    /// Obsolete or disabled buttons cannot send a press.
    pub fn press(&mut self, handle: u32) -> Option<Command> {
        let (id, _) = self.handles.iter().find(|(_, value)| **value == handle)?;
        let node = self.runtime.tree().get(id)?;
        if node.kind.as_type() != Some("button") || node.props.contains_key("disabled") {
            return None;
        }
        self.runtime.event(id, EventKind::Press, vec![])
    }
}

#[cfg(target_arch = "wasm32")]
pub fn render(batch: &str) {
    #[link(wasm_import_module = "byo")]
    unsafe extern "C" {
        fn commit(ptr: *const u8, len: usize);
    }
    // SAFETY: the bundled JS host decodes synchronously and retains no pointer.
    unsafe { commit(batch.as_ptr(), batch.len()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use byo::parser::parse;

    #[test]
    fn handles_survive_patches_but_not_removal() {
        let mut web = Web::default();
        let batch = web.apply(&parse("+button b label=Go disabled").unwrap());
        let data: Value = serde_json::from_str(&batch).unwrap();
        let handle = data["nodes"][0]["handle"].as_u64().unwrap() as u32;
        assert!(web.press(handle).is_none());
        web.apply(&parse("@button b ~disabled").unwrap());
        assert!(
            matches!(web.press(handle), Some(Command::Event {id, kind: EventKind::Press, ..}) if id == "b")
        );
        web.apply(&parse("-button b").unwrap());
        web.apply(&parse("+button b").unwrap());
        assert!(web.press(handle).is_none());
    }
}
