//! Single-application BYO host. The caller owns the event loop and all platform handles.
//! See the counter example for both directions of the protocol.

use std::collections::HashMap;

use byo::lexer::ParseError;
use byo::parser::parse_bytes;
use byo::scanner::{Handler, Scanner};
use byo::tree::{ObjectState, ObjectTree};
use byo::{Command, EventKind, Prop};

#[cfg(feature = "bridge")]
pub mod bridge;
#[cfg(feature = "layout")]
pub mod layout;
#[cfg(feature = "links")]
pub mod links;
#[cfg(feature = "bridge")]
pub mod services;
pub use byo::controls;
pub mod navigation;
pub mod routes;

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
    pub operations: HashMap<String, String>,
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
    routes: routes::Routes,
}

impl Runtime {
    pub fn tree(&self) -> &ObjectTree {
        &self.tree
    }

    /// Apply a complete batch. The host can dispatch non-tree commands
    /// separately using the same input slice. Repeated writes coalesce.
    ///
    /// Panics on invalid navigation declarations. Use `try_apply` for external input.
    pub fn apply(&mut self, commands: &[Command]) -> Changes {
        self.try_apply(commands)
            .expect("invalid BYO navigation batch")
    }

    pub fn routes(&self) -> &routes::Routes {
        &self.routes
    }

    /// Validate a routing batch before publishing either tree or stack changes.
    pub fn try_apply(&mut self, commands: &[Command]) -> Result<Changes, String> {
        let mut commands = navigation::scope_slots(commands);
        let mut changes = Changes::default();
        let affected = commands.iter().any(|cmd| match cmd {
            Command::Upsert { kind, id, .. } | Command::Patch { kind, id, .. } => {
                kind == "navigation-view"
                    || self
                        .tree
                        .get(&id.to_string())
                        .is_some_and(|n| n.kind.as_type() == Some("navigation-view"))
            }
            Command::Destroy { .. } => !self.tree.objects_of_type("navigation-view").is_empty(),
            _ => false,
        });
        if affected {
            let ops = routes::take_operations(&mut commands)?;
            let mut next = self.tree.clone();
            next.apply(&commands, str::to_owned, |_, _| ());
            let mut routes = self.routes.clone();
            changes.operations = routes.reconcile(&self.tree, &next, &ops)?;
            self.tree = next;
            self.routes = routes;
        } else {
            self.tree.apply(&commands, str::to_owned, |_, _| ());
        }
        self.previous.retain(|id, _| {
            let present = self.tree.get(id).is_some();
            if !present {
                changes.removed.push(id.clone());
            }
            present
        });
        for node in self.tree.values() {
            if !changes.operations.contains_key(&node.id)
                && self.previous.get(&node.id).is_some_and(|old| {
                    old.kind == node.kind
                        && old.props == node.props
                        && old.parent == node.parent
                        && old.children == node.children
                })
            {
                continue;
            }
            changes.changed.push(node.id.clone());
            self.previous.insert(node.id.clone(), node.clone());
        }
        Ok(changes)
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

/// User actions translated by the native and browser adapters.
pub enum Action {
    #[cfg(feature = "bridge")]
    Service(String),
    Press,
    Back,
    Navigate(String),
    Close,
    Input(String),
    Change(String),
    Enter(String),
    Key {
        down: bool,
        key: String,
        code: String,
        modifiers: u8,
    },
    Blur,
    Paste(String),
    Configure {
        width: u32,
        height: u32,
        phone: bool,
    },
    Answer(String, String, bool),
    Scroll(i32, i32),
    Resize(u32, u32, u32, u32),
    Range(usize, usize),
    Select(usize),
    Open(usize),
    Done,
    Context(String, i32, i32),
}

impl Runtime {
    /// Use the object's semantic kind to decide which BYO event is appropriate.
    pub fn control(&mut self, id: &str, action: Action) -> Option<Command> {
        use byo::tree::PropValue;
        let node = self.tree.get(&id.to_owned())?;
        let enabled = |key: &str| match node.props.get(key) {
            Some(PropValue::Str(s)) => !matches!(s.as_str(), "false" | "0"),
            Some(PropValue::Flag) => true,
            None => false,
        };
        if enabled("disabled") {
            return None;
        }
        let text = |name: &str| match node.props.get(name) {
            Some(PropValue::Str(s)) => s.as_str(),
            _ => "",
        };
        let listens = |event| text("events").split(',').any(|e| e.trim() == event);
        let in_list = |i: usize| text("count").parse::<usize>().is_ok_and(|n| i < n);
        let option = |v: &str| {
            controls::options(text("options"))
                .iter()
                .any(|(k, _)| *k == v)
        };
        let number = |name| text(name).parse::<f64>().ok().filter(|n| n.is_finite());
        let (kind, props) = match (node.kind.as_type()?, action) {
            ("navigation-view", Action::Back)
                if navigation::Navigation::for_view(node, false).back =>
            {
                (EventKind::from_wire("back"), vec![])
            }
            ("navigation-view", Action::Navigate(route)) if !routes::is_private(node) => (
                EventKind::from_wire("byo.navigate"),
                vec![Prop::val("route", route)],
            ),
            ("select" | "radio-group" | "segmented", Action::Change(v)) if option(&v) => {
                (EventKind::Change, vec![Prop::val("value", v)])
            }
            ("scroll-view", Action::Scroll(x, y))
                if !node.props.contains_key("events") || listens("scroll") =>
            {
                (
                    EventKind::Scroll,
                    vec![
                        Prop::val("scroll-x", x.to_string()),
                        Prop::val("scroll-y", y.to_string()),
                    ],
                )
            }
            ("scroll-view", Action::Resize(w, h, cw, ch))
                if !node.props.contains_key("events") || listens("resize") =>
            {
                (
                    EventKind::Resize,
                    vec![
                        Prop::val("width", w.to_string()),
                        Prop::val("height", h.to_string()),
                        Prop::val("content-width", cw.to_string()),
                        Prop::val("content-height", ch.to_string()),
                    ],
                )
            }
            ("alert", Action::Answer(button, field, checked)) => {
                let alert = controls::alert(
                    text("buttons"),
                    text("danger"),
                    text("default"),
                    text("cancel"),
                );
                if !alert.buttons.iter().any(|(name, _)| *name == button)
                    || (button == alert.primary && enabled("required") && field.trim().is_empty())
                {
                    return None;
                }
                let mut answer = vec![Prop::val("button", button)];
                if node.props.contains_key("field") {
                    answer.push(Prop::val("text", field));
                }
                if checked && node.props.contains_key("check") {
                    answer.push(Prop::flag("checked"));
                }
                (EventKind::Press, answer)
            }
            ("popup", Action::Close) => (EventKind::from_wire("close"), vec![]),
            ("view", Action::Context(target, x, y)) if listens("pointerdown") => {
                let item = self.tree.get(&target)?;
                let list = self.tree.get(item.parent.as_ref()?)?;
                if item.kind.as_type() != Some("list-item")
                    || list.kind.as_type() != Some("list-view")
                    || list.parent.as_deref() != Some(id)
                {
                    return None;
                }
                (
                    EventKind::from_wire("pointerdown"),
                    vec![
                        Prop::val("button", "2"),
                        Prop::val("target", target),
                        Prop::val("client-x", x.to_string()),
                        Prop::val("client-y", y.to_string()),
                    ],
                )
            }
            ("view", Action::Press) if listens("pointerdown") => (
                EventKind::from_wire("pointerdown"),
                vec![Prop::val("button", "0")],
            ),
            (
                "view",
                Action::Key {
                    down,
                    key,
                    code,
                    modifiers,
                },
            ) if listens(if down { "keydown" } else { "keyup" }) => {
                let mut props = vec![Prop::val("key", key), Prop::val("code", code)];
                for (bit, name) in ["mod-ctrl", "mod-shift", "mod-alt", "mod-meta"]
                    .iter()
                    .enumerate()
                {
                    if modifiers & (1 << bit) != 0 {
                        props.push(Prop::flag(*name));
                    }
                }
                (
                    EventKind::from_wire(if down { "keydown" } else { "keyup" }),
                    props,
                )
            }
            ("view", Action::Blur) if listens("blur") => (EventKind::from_wire("blur"), vec![]),
            ("view", Action::Paste(text)) if listens("paste") && text.len() <= 65536 => {
                (EventKind::from_wire("paste"), vec![Prop::val("text", text)])
            }
            (
                "app-window",
                Action::Configure {
                    width,
                    height,
                    phone,
                },
            ) if width > 0 && height > 0 => (
                EventKind::from_wire("configure"),
                vec![
                    Prop::val("width", width.to_string()),
                    Prop::val("height", height.to_string()),
                    Prop::val("mode", "maximized"),
                    Prop::val("device", if phone { "phone" } else { "web" }),
                ],
            ),
            ("list-view", Action::Range(first, last)) if first <= last && in_list(last) => (
                EventKind::from_wire("range"),
                vec![
                    Prop::val("first", first.to_string()),
                    Prop::val("last", last.to_string()),
                ],
            ),
            ("list-view", Action::Select(i)) if in_list(i) => (
                EventKind::from_wire("select"),
                vec![
                    Prop::val("current", i.to_string()),
                    Prop::val("selected", i.to_string()),
                ],
            ),
            ("list-view", Action::Open(i)) if in_list(i) => (
                EventKind::from_wire("open"),
                vec![Prop::val("index", i.to_string())],
            ),
            ("share", Action::Done) => (EventKind::from_wire("done"), vec![]),
            ("button", Action::Press) => (EventKind::Press, vec![]),
            ("menu-item", Action::Press) => (EventKind::from_wire("activate"), vec![]),
            ("app-window", Action::Close)
                if node.props.contains_key("parent")
                    && (!node.props.contains_key("closable") || enabled("closable")) =>
            {
                (EventKind::from_wire("close"), vec![])
            }
            ("checkbox" | "switch", Action::Change(v))
                if matches!(v.as_str(), "true" | "false") =>
            {
                (EventKind::Change, vec![Prop::val("checked", v)])
            }
            ("stepper", Action::Change(v)) => {
                let amount = v.parse::<f64>().ok().filter(|n| n.is_finite())?;
                let min = number("min").unwrap_or(f64::MIN);
                let max = number("max").unwrap_or(f64::MAX).max(min);
                if !(min..=max).contains(&amount) {
                    return None;
                }
                (
                    EventKind::Change,
                    vec![Prop::val("value", amount.to_string())],
                )
            }
            ("slider" | "text-field", Action::Input(v)) => {
                (EventKind::Input, vec![Prop::val("value", v)])
            }
            ("slider" | "text-field", Action::Change(v)) => {
                (EventKind::Change, vec![Prop::val("value", v)])
            }
            ("text-field", Action::Enter(v)) => (
                EventKind::Change,
                vec![Prop::val("value", v), Prop::flag("entered")],
            ),
            _ => return None,
        };
        self.event(id, kind, props)
    }
}
