//! The browser side of a single BYO application. The host passes the JSON
//! returned by apply to the DOM renderer and returns numeric control handles.
use std::collections::HashMap;

use byo::{Command, tree::PropValue};
use byo_runtime::{Action, Runtime};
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
        let delta = match self.runtime.try_apply(commands) {
            Ok(delta) => delta,
            Err(message) => return json!({"error":message,"nodes":[],"removed":[]}).to_string(),
        };
        for id in &delta.removed {
            self.handles.remove(id);
        }
        let mut nodes = Vec::with_capacity(delta.changed.len());
        for id in delta.changed {
            let node = self.runtime.tree().get(&id).unwrap();
            let kind = node.kind.as_type().unwrap_or("view");
            let handle = if matches!(
                kind,
                "navigation-view" | "button" | "menu-item" | "text-field" | "checkbox" | "slider"
            ) || (kind == "app-window" && node.props.contains_key("parent"))
            {
                Some(*self.handles.entry(id.clone()).or_insert_with(|| {
                    self.next = self.next.checked_add(1).expect("control handle exhausted");
                    self.next
                }))
            } else {
                self.handles.remove(&id);
                None
            };
            let private = kind == "navigation-view" && byo_runtime::routes::is_private(node);
            let props: Value = node
                .props
                .iter()
                .filter(|(key, _)| !private || !matches!(key.as_str(), "route" | "name"))
                .map(|(key, value)| {
                    let value = match value {
                        PropValue::Flag => Value::Bool(true),
                        PropValue::Str(s) => Value::String(s.clone()),
                    };
                    (key.clone(), value)
                })
                .collect();
            let navigation = (kind == "navigation-view").then(|| {
                use byo_runtime::navigation::{BACK_EDGE, Navigation, SLIDE_MS, SPLIT_WIDTH, sidebar_id};
                let panes = |wide| {
                    let n = Navigation::for_view(node, wide);
                    json!({"sidebar":n.sidebar,"content":n.content,"back":n.back})
                };
                json!({"sidebar":sidebar_id(&id), "split":SPLIT_WIDTH, "edge":BACK_EDGE, "duration":SLIDE_MS, "reverse":props["first"]=="content",
                       "compact":panes(false), "wide":panes(true)})
            });
            nodes.push(json!({
                "navigation": navigation, "operation":delta.operations.get(&id),
                "id": id, "kind": kind, "props": props, "handle": handle,
                "children": node.children, "parent": node.parent,
            }));
        }
        json!({"nodes": nodes, "removed": delta.removed}).to_string()
    }

    pub fn control(&mut self, handle: u32, action: Action) -> Option<Command> {
        let (id, _) = self.handles.iter().find(|(_, value)| **value == handle)?;
        self.runtime.control(id, action)
    }

    pub fn close(&mut self, handle: u32) -> Option<Command> {
        self.control(handle, Action::Close)
    }

    pub fn press(&mut self, handle: u32) -> Option<Command> {
        self.control(handle, Action::Press)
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
    use byo::{EventKind, parser::parse};

    #[test]
    fn private_routes_never_cross_the_browser_bridge() {
        let mut web = Web::default();
        let batch =
            web.apply(&parse("+navigation-view panel name=login route=secret private").unwrap());
        assert!(!batch.contains("secret"));
        assert!(!batch.contains("login"));
        let data: Value = serde_json::from_str(&batch).unwrap();
        let handle = data["nodes"][0]["handle"].as_u64().unwrap() as u32;
        assert!(
            web.control(handle, Action::Navigate("foreign".into()))
                .is_none()
        );
        let invalid = web.apply(&parse("@navigation-view panel ~private").unwrap());
        assert!(invalid.contains("error"));
        assert!(!invalid.contains("secret"));
    }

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
