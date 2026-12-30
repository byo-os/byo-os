//! Platform-neutral record batches for hosts that use a JSON interface.
//! Only numeric handles cross the callback boundary.
use std::collections::HashMap;

use crate::{Action, Runtime};
use byo::{Command, tree::PropValue};
use serde_json::{Value, json};

/// Numeric callback ABI shared by the Qt and WASM adapters. Read the optional
/// UTF-8 payload only for actions that actually consume one.
pub fn action(code: u32, value: impl FnOnce() -> Option<String>) -> Option<Action> {
    match code {
        0 => Some(Action::Press),
        1 => Some(Action::Close),
        2 => value().map(Action::Input),
        3 => value().map(Action::Change),
        4 => value().map(Action::Enter),
        5 => Some(Action::Back),
        6 => value().map(Action::Navigate),
        7 | 8 => {
            let down = code == 7;
            let (key, code, modifiers) = serde_json::from_str(&value()?).ok()?;
            Some(Action::Key {
                down,
                key,
                code,
                modifiers,
            })
        }
        9 => Some(Action::Blur),
        10 => value().map(Action::Paste),
        11 => {
            let (width, height, phone) = serde_json::from_str(&value()?).ok()?;
            Some(Action::Configure {
                width,
                height,
                phone,
            })
        }
        12 => {
            let (first, last) = serde_json::from_str(&value()?).ok()?;
            Some(Action::Range(first, last))
        }
        13 => Some(Action::Select(value()?.parse().ok()?)),
        14 => Some(Action::Open(value()?.parse().ok()?)),
        15 => Some(Action::Done),
        16 => {
            let (target, x, y) = serde_json::from_str(&value()?).ok()?;
            Some(Action::Context(target, x, y))
        }
        17 => {
            let (x, y) = serde_json::from_str(&value()?).ok()?;
            Some(Action::Scroll(x, y))
        }
        18 => {
            let (w, h, cw, ch) = serde_json::from_str(&value()?).ok()?;
            Some(Action::Resize(w, h, cw, ch))
        }
        19 => {
            let (button, field, checked) = serde_json::from_str(&value()?).ok()?;
            Some(Action::Answer(button, field, checked))
        }
        40 => value().map(Action::Service),
        _ => None,
    }
}

#[derive(Default)]
pub struct Bridge {
    runtime: Runtime,
    services: crate::services::Services,
    handles: HashMap<String, u32>,
    next: u32,
    public: std::collections::HashSet<String>,
    checkpoints: std::collections::VecDeque<(u32, crate::routes::Checkpoint)>,
    serial: u32,
}

impl Bridge {
    /// Project the final state of each changed object once per batch.
    pub fn apply(&mut self, commands: &[Command]) -> String {
        let delta = match self.runtime.try_apply(commands) {
            Ok(delta) => delta,
            Err(message) => return json!({"error":message,"nodes":[],"removed":[]}).to_string(),
        };
        let mut record = false;
        for id in &delta.removed {
            record |= self.public.remove(id);
            self.handles.remove(id);
        }

        let mut nodes = Vec::with_capacity(delta.changed.len());
        for id in delta.changed {
            let node = self.runtime.tree().get(&id).unwrap();
            let kind = node.kind.as_type().unwrap_or("view");
            let handle = if matches!(
                kind,
                "navigation-view"
                    | "button"
                    | "menu-item"
                    | "text-field"
                    | "checkbox"
                    | "slider"
                    | "select"
                    | "segmented"
                    | "switch"
                    | "radio-group"
                    | "stepper"
                    | "alert"
                    | "scroll-view"
                    | "list-view"
                    | "popup"
                    | "share"
                    | "app-window"
            ) || (kind == "view" && node.props.contains_key("events"))
            {
                Some(*self.handles.entry(id.clone()).or_insert_with(|| {
                    self.next = self.next.checked_add(1).expect("control handle exhausted");
                    self.next
                }))
            } else {
                self.handles.remove(&id);
                None
            };
            let private = kind == "navigation-view" && crate::routes::is_private(node);
            if kind == "navigation-view" && !private {
                record |= self.public.insert(id.clone()) || delta.operations.contains_key(&id);
            } else {
                record |= self.public.remove(&id);
            }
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
                use crate::navigation::{BACK_EDGE, Navigation, SLIDE_MS, SPLIT_WIDTH, sidebar_id};
                let panes = |wide| {
                    let n = Navigation::for_view(node, wide);
                    json!({"sidebar":n.sidebar,"content":n.content,"back":n.back})
                };
                json!({"sidebar":sidebar_id(&id), "split":SPLIT_WIDTH, "edge":BACK_EDGE, "duration":SLIDE_MS, "reverse":props["first"]=="content",
                       "compact":panes(false), "wide":panes(true)})
            });
            let options = matches!(kind, "select" | "segmented" | "radio-group")
                .then(|| byo::controls::options(props["options"].as_str().unwrap_or_default()));
            let needs_menu = options
                .as_ref()
                .is_some_and(|o| byo::controls::needs_menu(o));
            let mut record_node = json!({
                "navigation": navigation, "operation":delta.operations.get(&id),
                "id": id, "kind": kind, "props": props, "handle": handle,
                "children": node.children, "parent": node.parent,
            });
            if let Some(options) = options {
                record_node["options"] = json!(options);
                record_node["needsMenu"] = json!(needs_menu);
            }
            if kind == "alert" {
                let text = |key: &str| props[key].as_str().unwrap_or_default();
                let alert = byo::controls::alert(
                    text("buttons"),
                    text("danger"),
                    text("default"),
                    text("cancel"),
                );
                record_node["alert"] =
                    json!({"buttons":alert.buttons,"primary":alert.primary,"escape":alert.escape});
            }
            if kind == "stepper" {
                let number = |key: &str| {
                    props[key]
                        .as_str()?
                        .parse::<f64>()
                        .ok()
                        .filter(|n| n.is_finite())
                };
                if let Some(value) = number("value") {
                    record_node["steps"] = json!([-1., 1.].map(|delta| {
                        byo::controls::stepped(
                            value,
                            delta,
                            number("min"),
                            number("max"),
                            number("step"),
                        )
                        .unwrap_or(value)
                    }));
                }
            }
            nodes.push(record_node);
        }
        if record && let Some(checkpoint) = self.runtime.routes.checkpoint(self.runtime.tree()) {
            self.serial = self.serial.checked_add(1).expect("history exhausted");
            if self.checkpoints.len() == 50 {
                self.checkpoints.pop_front();
            }
            self.checkpoints.push_back((self.serial, checkpoint));
        }
        let customize = commands.iter().rev().find_map(|cmd| match cmd {
            Command::Message { kind, target, .. } if kind.as_str() == "customize" => {
                Some(target.as_ref())
            }
            _ => None,
        });
        let focus = commands.iter().rev().find_map(|cmd| match cmd {
            Command::Message { kind, target, .. } if kind.as_str() == "focus" => {
                Some(target.as_ref())
            }
            _ => None,
        });
        let services = self.services.project(commands, &nodes, &delta.removed);
        json!({"services": services, "nodes": nodes, "removed": delta.removed, "focus":focus, "customize":customize,
            "checkpoint": record.then_some(self.serial)})
        .to_string()
    }

    /// Only reinstate local entry IDs after the app has validated the destination.
    pub fn restore(&mut self, token: u32) -> bool {
        let Some((_, saved)) = self.checkpoints.iter().find(|(key, _)| *key == token) else {
            return false;
        };
        self.runtime.routes.restore(&self.runtime.tree, saved)
    }

    #[cfg(feature = "links")]
    pub fn link_events(&mut self, link: &str) -> Result<Vec<Command>, String> {
        self.runtime.link_events(link)
    }

    pub fn control(&mut self, handle: u32, action: Action) -> Option<Command> {
        if let Action::Service(payload) = action {
            return self.services.reply(&mut self.runtime, handle, &payload);
        }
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

#[cfg(test)]
mod tests {
    use super::*;
    use byo::{EventKind, parser::parse};

    #[test]
    fn duplicate_urls_restore_distinct_entries_without_rewinding_private_navigation() {
        let mut host = Bridge::default();
        let mut apply = |s: &str| {
            let batch = host.apply(&parse(s).unwrap());
            let data: Value = serde_json::from_str(&batch).unwrap();
            data["checkpoint"].as_u64().unwrap() as u32
        };
        let first = apply(
            "+navigation-view n name=primary route=home +navigation-view a name=auth route=login private",
        );
        let second =
            apply("@navigation-view n route=home operation=push @navigation-view a route=verify");
        assert_ne!(first, second);
        let original = host.runtime.routes().stack("primary").to_vec();
        assert!(host.restore(first));
        assert_eq!(host.runtime.routes().stack("primary"), &original[..1]);
        assert_eq!(host.runtime.routes().stack("auth")[1].route, "verify");
        assert!(host.restore(second));
        assert_eq!(host.runtime.routes().stack("primary"), original);
        host.apply(&parse("@navigation-view n route=another").unwrap());
        assert!(!host.restore(second));
        assert!(!host.restore(u32::MAX));
    }

    #[test]
    fn private_routes_never_cross_the_browser_bridge() {
        let mut web = Bridge::default();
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
        let mut web = Bridge::default();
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
