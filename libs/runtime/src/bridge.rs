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
        20 => {
            let (state, position, duration, error) = serde_json::from_str(&value()?).ok()?;
            Some(Action::Media(state, position, duration, error))
        }
        21 => {
            let (kind, paths, name) = serde_json::from_str(&value()?).ok()?;
            Some(Action::Files(kind, paths, name))
        }
        22 => {
            let (kind, family, size, weight, italic) = serde_json::from_str(&value()?).ok()?;
            Some(Action::Font(kind, family, size, weight, italic))
        }
        23 => {
            let (mime, w, h, error) = serde_json::from_str(&value()?).ok()?;
            Some(Action::ImageLoaded(mime, w, h, error))
        }
        24 => {
            let (path, mime, w, h) = serde_json::from_str(&value()?).ok()?;
            Some(Action::ImagePicked(path, mime, w, h))
        }
        25 => {
            let (data, undo, redo) = serde_json::from_str(&value()?).ok()?;
            Some(Action::Marks(data, undo, redo))
        }
        26 => {
            let (event, x, y, cx, cy, button, mods) = serde_json::from_str(&value()?).ok()?;
            Some(Action::Pointer(event, x, y, cx, cy, button, mods))
        }
        27 => {
            let (text, spans, paragraphs) = serde_json::from_str(&value()?).ok()?;
            Some(Action::RichInput(text, spans, paragraphs))
        }
        28 => {
            let (paragraph, styles, link) = serde_json::from_str(&value()?).ok()?;
            Some(Action::Format(paragraph, styles, link))
        }
        29 => {
            let (selected, current) = serde_json::from_str(&value()?).ok()?;
            Some(Action::SelectMany(selected, current))
        }
        30 => {
            let (column, descending) = serde_json::from_str(&value()?).ok()?;
            Some(Action::Sort(column, descending))
        }
        40 => value().map(Action::Service),
        _ => None,
    }
}

/// See `CONTROLS.md`, `TABS.md`, `INPUT.md` and `MEDIA.md`.
const MESSAGES: [&str; 12] = [
    "scroll-to",
    "scroll-by",
    "reveal",
    "toggle",
    "step",
    "blur",
    "play",
    "pause",
    "stop",
    "seek",
    "set",
    "close",
];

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
    /// Desktop navigation views use names as layout preference keys and
    /// may switch them at runtime. They don't participate in URL history.
    pub fn desktop() -> Self {
        let mut bridge = Self::default();
        bridge.runtime.desktop_navigation = true;
        bridge
    }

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
                    | "tty"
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
                    | "grid-view"
                    | "source-list"
                    | "source-item"
                    | "file-preview"
                    | "file-view"
                    | "file-browser"
                    | "media-view"
                    | "share-bar"
                    | "tabs"
                    | "tab-view"
                    | "tab"
                    | "color-well"
                    | "color-dialog"
                    | "font-dialog"
                    | "image-picker"
                    | "print-dialog"
                    | "annotation-view"
                    | "popup"
                    | "share"
                    | "app-window"
            ) || (matches!(kind, "view" | "text" | "layer" | "window")
                && node.props.contains_key("events"))
            {
                Some(*self.handles.entry(id.clone()).or_insert_with(|| {
                    self.next = self.next.checked_add(1).expect("control handle exhausted");
                    self.next
                }))
            } else {
                self.handles.remove(&id);
                None
            };
            let private = kind == "navigation-view"
                && (self.runtime.desktop_navigation || crate::routes::is_private(node));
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
            let options = matches!(
                kind,
                "select" | "segmented" | "radio-group" | "tabs" | "share-bar"
            )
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
        let formats: Vec<_> = commands.iter().filter_map(|command| {
            let Command::Message { kind, target, props, .. } = command else { return None };
            if kind.as_str() != "format" || self.runtime.tree().get(&target.to_string())?.kind.as_type() != Some("text-field") {
                return None;
            }
            props.iter().find_map(|prop| match prop {
                byo::Prop::Value {key, value} if matches!(key.as_ref(), "paragraph" | "style" | "link") =>
                    Some(json!({"id":target.as_ref(), "key":key.as_ref(), "value":value.as_ref()})),
                _ => None,
            })
        }).collect();
        let list_messages: Vec<_> = commands
            .iter()
            .filter_map(|cmd| {
                let Command::Message {
                    kind,
                    target,
                    props,
                    ..
                } = cmd
                else {
                    return None;
                };
                let key = match kind.as_str() {
                    "select" => "selected",
                    "reveal" => "index",
                    _ => return None,
                };
                let node = self.runtime.tree().get(&target.to_string())?;
                if !matches!(
                    node.kind.as_type(),
                    Some("source-list" | "list-view" | "grid-view")
                ) {
                    return None;
                }
                props.iter().find_map(|prop| match prop {
                    byo::Prop::Value { key: k, value } if k == key => Some(
                        json!({"id":target.as_ref(),"kind":kind.as_str(),"value":value.as_ref()}),
                    ),
                    _ => None,
                })
            })
            .collect();
        // What else a renderer can do by itself. It ignores those that its objects don't know.
        let messages: Vec<_> = commands
            .iter()
            .filter_map(|command| {
                let Command::Message {
                    kind,
                    target,
                    props,
                    ..
                } = command
                else {
                    return None;
                };
                if !MESSAGES.contains(&kind.as_str()) {
                    return None;
                }
                self.runtime.tree().get(&target.to_string())?;
                let props: serde_json::Map<_, _> = props
                    .iter()
                    .filter_map(|prop| match prop {
                        byo::Prop::Value { key, value } => {
                            Some((key.to_string(), Value::String(value.to_string())))
                        }
                        byo::Prop::Boolean { key } => Some((key.to_string(), Value::Bool(true))),
                        _ => None,
                    })
                    .collect();
                Some(json!({"id":target.as_ref(),"kind":kind.as_str(),"props":props}))
            })
            .collect();
        let services = self
            .services
            .project(&self.runtime, commands, &nodes, &delta.removed);
        json!({"formats":formats,"messages":messages,"listMessages":list_messages,"services": services, "nodes": nodes, "removed": delta.removed, "focus":focus, "customize":customize,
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
    fn browser_controls_validate_callbacks_against_live_props() {
        let mut web = Bridge::default();
        let batch = web.apply(
            &parse(
                r#"
            +source-list places {
                +source-item h index=0 heading collapsible
                +source-item a index=1 disabled
                +source-item b index=2 action=Eject
            }
            +grid-view grid count=20
            +tab-view docs new { +tab fixed fixed +tab page }
            +tabs sections options="a=A\nb=B" { ::a { +text title } ::b {} }
            +color-well ink
            +color-dialog colors
            +share-bar parts selectable options="apps=3 blue Apps"
            +media-view film path=movie events=state
            +text caption content=Label events="click verbose"
            +layer surface events=pointerdown
            +window frame events=resize
            +text-field name read-only
            +text-field note rich events="input,format"
            .format note paragraph=bullet
            .format grid style=bold
            +file-browser files multiple
            +file-view folder
            +font-dialog fonts modal
            +image-picker crop
            +annotation-view marks
            +print-dialog print
            .select grid selected=3 .reveal grid index=4
        "#,
            )
            .unwrap(),
        );
        let data: Value = serde_json::from_str(&batch).unwrap();
        let node = |id: &str| {
            data["nodes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|n| n["id"] == id)
                .unwrap()
        };
        assert_eq!(node("sections")["children"][0], "/slot/sections/a");
        assert_eq!(data["listMessages"][0]["value"], "3");
        assert_eq!(data["listMessages"][1]["value"], "4");
        assert_eq!(
            data["formats"],
            json!([{"id":"note","key":"paragraph","value":"bullet"}])
        );
        assert_eq!(node("parts")["options"][0][0], "apps");
        let mut call = |id: &str, code, value: &str| {
            let handle = node(id)["handle"].as_u64().unwrap() as u32;
            let event = web.control(handle, action(code, || Some(value.into()))?)?;
            let Command::Event {
                kind, id: target, ..
            } = event
            else {
                panic!()
            };
            assert_eq!(target, id);
            Some(kind.as_str().to_owned())
        };
        assert!(call("name", 27, r#"["x","",""]"#).is_none());
        for (id, code, value, event) in [
            ("caption", 0, "", "click"),
            (
                "surface",
                26,
                r#"["pointerdown",0,0,0,0,0,0]"#,
                "pointerdown",
            ),
            ("frame", 18, "[300,200,0,0]", "resize"),
            ("note", 27, r#"["x","0-1 bold","0 number"]"#, "input"),
            ("note", 28, r#"["number",["bold"],""]"#, "format"),
            (
                "files",
                21,
                r#"["navigate","byo-file://token/notes","notes"]"#,
                "navigate",
            ),
            (
                "folder",
                21,
                r#"["open","byo-file://token/file",""]"#,
                "open",
            ),
            ("fonts", 22, r#"["select","serif",13,400,false]"#, "select"),
            ("marks", 23, r#"["image/png",40,52,""]"#, "load"),
            (
                "crop",
                24,
                r#"["byo-file://token/file","image/png",40,52]"#,
                "select",
            ),
            ("marks", 25, r#"["+page _ number=1",false,true]"#, "change"),
            ("print", 1, "", "close"),
            ("places", 13, "2", "select"),
            ("b", 0, "", "press"),
            ("h", 3, "true", "change"),
            ("grid", 12, "[0,19]", "range"),
            ("grid", 14, "19", "open"),
            ("docs", 0, "", "new"),
            ("page", 1, "", "close"),
            ("page", 0, "", "select"),
            ("sections", 3, "b", "change"),
            ("ink", 2, "#abc123ff", "input"),
            ("colors", 1, "", "close"),
            ("parts", 3, "apps", "change"),
            ("film", 20, r#"["playing",1.0,5.5,""]"#, "state"),
        ] {
            assert_eq!(call(id, code, value).as_deref(), Some(event), "{id}");
        }
        for (id, code, value) in [
            ("files", 21, r#"["open","/a/file",""]"#),
            ("fonts", 22, r#"["change","serif",13,400,false]"#),
            ("crop", 24, r#"["byo-file://token/file","image/png",0,52]"#),
            ("marks", 23, r#"["text/plain",2,52,""]"#),
            ("places", 13, "0"),
            ("places", 13, "1"),
            ("places", 13, "3"),
            ("b", 3, "true"),
            ("grid", 12, "[0,20]"),
            ("fixed", 1, ""),
            ("sections", 3, "c"),
            ("parts", 3, "foreign"),
            ("ink", 3, "#zz1234"),
            ("film", 20, r#"["position",1,2,""]"#),
            ("film", 20, r#"["playing",-1,2,""]"#),
            ("name", 2, "forged"),
        ] {
            assert_eq!(call(id, code, value), None, "{id}");
        }
    }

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

#[test]
fn desktop_navigation_has_no_history() {
    let mut bridge = Bridge::desktop();
    for frame in [
        "+navigation-view nav name=app/lists",
        "@navigation-view nav name=app/list showing=content",
        "+navigation-view pages",
    ] {
        let json = bridge.apply(&byo::parser::parse(frame).unwrap());
        assert!(!json.contains("error"), "{json}");
        assert!(json.contains("sidebar"));
        assert!(!json.contains("app/"));
    }
}
