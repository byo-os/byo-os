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
    /// Each type of event has a counter of its own.
    sequences: HashMap<String, u64>,
    /// How many objects without a name there have been
    unnamed: u64,
    routes: routes::Routes,
    desktop_navigation: bool,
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
        let commands = self.complete(commands);
        let mut commands = navigation::scope_slots(&commands);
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
        if affected && !self.desktop_navigation {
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

    /// Do what the orchestrator does before the tree: name what has no name, and remove what was in an object that
    /// becomes one of another type, or in a slot that is empty now.
    fn complete<'a>(&mut self, commands: &'a [Command]) -> std::borrow::Cow<'a, [Command]> {
        let is_other_type = |tree: &ObjectTree, kind: &str, id: &str| {
            let old = tree.get(&id.to_owned());
            old.is_some_and(|old| old.kind.as_type().is_some_and(|k| k != kind))
        };
        let needs_work = commands
            .iter()
            .enumerate()
            .any(|(i, command)| match command {
                Command::Upsert { kind, id, .. } => {
                    id == "_" || is_other_type(&self.tree, kind, id)
                }
                Command::Push { slot: Some(_) } => {
                    matches!(commands.get(i + 1), Some(Command::Pop))
                }
                _ => false,
            });
        if !needs_work {
            return commands.into();
        }
        let mut all = Vec::with_capacity(commands.len());
        let (mut around, mut last) = (Vec::new(), String::new());
        let clear = |tree: &ObjectTree, id: &str, all: &mut Vec<Command>| {
            let children = tree.get(&id.to_owned()).map(|o| o.children.clone());
            all.extend(children.into_iter().flatten().map(|id| Command::Destroy {
                kind: "view".into(),
                id: id.into(),
            }));
        };
        for (i, command) in commands.iter().enumerate() {
            let mut command = command.clone();
            match &mut command {
                Command::Upsert { kind, id, .. } => {
                    if id == "_" {
                        self.unnamed += 1;
                        *id = format!("_anon-{}", self.unnamed).into();
                    } else if is_other_type(&self.tree, kind, id) {
                        clear(&self.tree, id, &mut all);
                    }
                    last = id.to_string();
                }
                Command::Patch { id, .. } => last = id.to_string(),
                Command::Push { slot } => {
                    if let Some(name) = slot {
                        let parent = around.last().unwrap_or(&last);
                        last = format!("/slot/{parent}/{name}");
                        if matches!(commands.get(i + 1), Some(Command::Pop)) {
                            clear(&self.tree, &last, &mut all);
                        }
                    }
                    around.push(last.clone());
                }
                Command::Pop => last = around.pop().unwrap_or_default(),
                _ => {}
            }
            all.push(command);
        }
        all.into()
    }

    /// Return a typed event for embedded delivery or framing with Emitter::commands.
    /// Ignore callbacks for objects that have already disappeared.
    pub fn event(&mut self, id: &str, kind: EventKind, props: Vec<Prop>) -> Option<Command> {
        let target = self.tree.get(&id.to_owned())?;
        target.kind.as_type()?;
        let sequence = self.sequences.entry(kind.as_str().to_owned()).or_default();
        *sequence += 1;
        let seq = *sequence;
        Some(Command::Event {
            kind,
            seq,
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
    RichInput(String, String, String),
    Format(String, Vec<String>, String),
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
    ImageLoaded(String, u32, u32, String),
    ImagePicked(String, String, u32, u32),
    Marks(String, bool, bool),
    Font(String, String, f64, u16, bool),
    Files(String, String, String),
    Media(String, f64, f64, String),
    Scroll(i32, i32),
    Resize(u32, u32, u32, u32),
    Range(usize, usize),
    Select(usize),
    /// Ranges such as `0-4 7`, and the one that was chosen last
    SelectMany(String, usize),
    /// The name of a column, and whether what is largest comes first
    Sort(String, bool),
    Open(usize),
    Done,
    Context(String, i32, i32),
    Pointer(String, i32, i32, i32, i32, i16, u8),
}

fn image_size(mime: &str, w: u32, h: u32) -> bool {
    matches!(mime, "image/png" | "image/jpeg" | "image/webp")
        && (1..=8192).contains(&w)
        && (1..=8192).contains(&h)
        && w * h <= 16_777_216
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
        let listens = |event| {
            text("events")
                .split(',')
                .any(|e| e.split_whitespace().next() == Some(event))
        };
        let in_list = |i: usize| {
            let count = text("count").parse::<usize>().ok();
            if node.kind.as_type() != Some("source-list") {
                return count.is_some_and(|n| i < n);
            }
            count.is_none_or(|n| i < n) && node.children.iter().any(|child| {
                self.tree.get(child).is_some_and(|row| {
                    row.kind.as_type() == Some("source-item")
                        && matches!(row.props.get("index"), Some(PropValue::Str(v)) if v.parse() == Ok(i))
                        && ["heading", "disabled", "hidden"].iter().all(|key| match row.props.get(*key) {
                            None => true,
                            Some(PropValue::Str(v)) => matches!(v.as_str(), "false" | "0"),
                            _ => false,
                        })
                })
            })
        };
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
            ("share-bar", Action::Change(v))
                if enabled("selectable") && (v.is_empty() || option(&v)) =>
            {
                (EventKind::Change, vec![Prop::val("value", v)])
            }
            ("select" | "radio-group" | "segmented" | "tabs", Action::Change(v)) if option(&v) => {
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
            ("tty", Action::Resize(w, h, _, _)) if w > 0 && h > 0 => (
                EventKind::from_wire("grid"),
                vec![
                    Prop::val("cols", (w / 8).clamp(1, 4096).to_string()),
                    Prop::val("rows", (h / 18).clamp(1, 4096).to_string()),
                    Prop::val("cell-width", "8"),
                    Prop::val("cell-height", "18"),
                ],
            ),
            ("view", Action::Input(text)) if listens("textinput") && text.len() <= 65536 => (
                EventKind::from_wire("textinput"),
                vec![Prop::val("text", text)],
            ),
            ("view" | "layer" | "window" | "text", Action::Resize(w, h, _, _))
                if listens("resize") =>
            {
                (
                    EventKind::Resize,
                    vec![
                        Prop::val("width", w.to_string()),
                        Prop::val("height", h.to_string()),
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
                    || !matches!(list.kind.as_type(), Some("list-view" | "grid-view"))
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
            (
                "view" | "layer" | "window" | "text",
                Action::Pointer(event, x, y, cx, cy, button, mods),
            ) if matches!(
                event.as_str(),
                "pointerdown"
                    | "pointerup"
                    | "pointermove"
                    | "pointercancel"
                    | "pointerleave"
                    | "dblclick"
                    | "click"
            ) && listens(&event) =>
            {
                let mut props = vec![
                    Prop::val("x", x.to_string()),
                    Prop::val("y", y.to_string()),
                    Prop::val("client-x", cx.to_string()),
                    Prop::val("client-y", cy.to_string()),
                    Prop::val("button", button.to_string()),
                ];
                for (bit, name) in ["mod-ctrl", "mod-shift", "mod-alt", "mod-meta"]
                    .iter()
                    .enumerate()
                {
                    if mods & (1 << bit) != 0 {
                        props.push(Prop::flag(*name));
                    }
                }
                (EventKind::from_wire(event), props)
            }
            ("view" | "layer" | "window" | "text", Action::Press) if listens("click") => (
                EventKind::from_wire("click"),
                vec![Prop::val("button", "0")],
            ),
            ("view" | "layer" | "window" | "text", Action::Press) if listens("pointerdown") => (
                EventKind::from_wire("pointerdown"),
                vec![Prop::val("button", "0")],
            ),
            (
                "view" | "layer" | "window" | "text",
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
            ("view" | "layer" | "window" | "text", Action::Blur) if listens("blur") => {
                (EventKind::from_wire("blur"), vec![])
            }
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
                    Prop::val(
                        "mode",
                        if phone || enabled("fixed") {
                            "maximized"
                        } else {
                            "floating"
                        },
                    ),
                    Prop::val("device", if phone { "phone" } else { "web" }),
                ],
            ),
            ("source-list" | "grid-view" | "list-view", Action::Range(first, last))
                if first <= last && text("count").parse::<usize>().is_ok_and(|n| last < n) =>
            {
                (
                    EventKind::from_wire("range"),
                    vec![
                        Prop::val("first", first.to_string()),
                        Prop::val("last", last.to_string()),
                    ],
                )
            }
            ("list-view" | "grid-view" | "source-list", Action::Select(i))
                if in_list(i) && text("selection") != "none" =>
            {
                (
                    EventKind::from_wire("select"),
                    vec![
                        Prop::val("current", i.to_string()),
                        Prop::val("selected", i.to_string()),
                    ],
                )
            }
            ("list-view" | "grid-view", Action::SelectMany(selected, current))
                if text("selection") == "multiple"
                    && in_list(current)
                    && selected.split_whitespace().all(|range| {
                        let (first, last) = range.split_once('-').unwrap_or((range, range));
                        let ends = (first.parse::<usize>(), last.parse::<usize>());
                        matches!(ends, (Ok(first), Ok(last)) if first <= last && in_list(last))
                    }) =>
            {
                (
                    EventKind::from_wire("select"),
                    vec![
                        Prop::val("current", current.to_string()),
                        Prop::val("selected", selected),
                    ],
                )
            }
            ("list-view", Action::Sort(column, descending))
                if text("columns")
                    .lines()
                    .any(|line| line.split_once('=').is_some_and(|(name, _)| name == column)) =>
            {
                let mut props = vec![Prop::val("column", column)];
                props.extend(descending.then(|| Prop::flag("descending")));
                (EventKind::from_wire("sort"), props)
            }
            ("navigation-view", Action::Change(v)) if matches!(v.as_str(), "true" | "false") => {
                (EventKind::Change, vec![Prop::val("collapsed", v)])
            }
            ("list-view" | "grid-view" | "source-list", Action::Open(i)) if in_list(i) => (
                EventKind::from_wire("open"),
                vec![Prop::val("index", i.to_string())],
            ),
            ("source-item", Action::Press)
                if !text("action").is_empty() || !text("action-icon").is_empty() =>
            {
                (EventKind::Press, vec![])
            }
            ("source-item", Action::Change(v))
                if enabled("heading")
                    && enabled("collapsible")
                    && matches!(v.as_str(), "true" | "false") =>
            {
                (EventKind::Change, vec![Prop::val("collapsed", v)])
            }
            ("tab", Action::Press) => (EventKind::from_wire("select"), vec![]),
            ("tab", Action::Close) if !enabled("fixed") && !enabled("pinned") => {
                (EventKind::from_wire("close"), vec![])
            }
            ("tab-view", Action::Press) if enabled("new") => (EventKind::from_wire("new"), vec![]),
            ("file-preview", Action::ImageLoaded(mime, w, h, error)) if listens("load") => {
                let props = if !error.is_empty() {
                    vec![Prop::val("error", error)]
                } else if w > 0
                    && h > 0
                    && matches!(
                        mime.as_str(),
                        "image/png"
                            | "image/jpeg"
                            | "image/gif"
                            | "image/webp"
                            | "image/avif"
                            | "image/bmp"
                            | "image/x-icon"
                    )
                {
                    vec![
                        Prop::val("type", mime),
                        Prop::val("pages", "1"),
                        Prop::val("sizes", format!("{w}x{h}")),
                    ]
                } else {
                    return None;
                };
                (EventKind::from_wire("load"), props)
            }
            ("annotation-view", Action::ImageLoaded(_, _, _, error)) if !error.is_empty() => (
                EventKind::from_wire("load"),
                vec![Prop::val("error", error)],
            ),
            ("annotation-view", Action::ImageLoaded(mime, w, h, _)) if image_size(&mime, w, h) => (
                EventKind::from_wire("load"),
                vec![
                    Prop::val("kind", mime),
                    Prop::val("pages", "1"),
                    Prop::val("width", w.to_string()),
                    Prop::val("height", h.to_string()),
                ],
            ),
            ("image-picker", Action::ImagePicked(path, mime, w, h))
                if image_size(&mime, w, h)
                    && path.starts_with("byo-file://")
                    && !path.chars().any(char::is_control) =>
            {
                (
                    EventKind::from_wire("select"),
                    vec![
                        Prop::val("path", path),
                        Prop::val("type", mime),
                        Prop::val("width", w.to_string()),
                        Prop::val("height", h.to_string()),
                    ],
                )
            }
            ("annotation-view", Action::Marks(data, undo, redo))
                if !enabled("read-only") && data.len() <= 8 * 1024 * 1024 =>
            {
                let mut props = vec![Prop::val("data", data)];
                if undo {
                    props.push(Prop::flag("undo"));
                }
                if redo {
                    props.push(Prop::flag("redo"));
                }
                (EventKind::Change, props)
            }
            ("print-dialog" | "image-picker" | "font-dialog" | "color-dialog", Action::Close) => {
                (EventKind::from_wire("close"), vec![])
            }
            ("color-well" | "color-dialog", action @ (Action::Input(_) | Action::Change(_))) => {
                let (event, v) = match action {
                    Action::Input(v) => (EventKind::from_wire("input"), v),
                    Action::Change(v) => (EventKind::Change, v),
                    _ => unreachable!(),
                };
                let hex = v.strip_prefix('#')?;
                if !matches!(hex.len(), 6 | 8) || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
                    return None;
                }
                (event, vec![Prop::val("value", v)])
            }
            ("font-dialog", Action::Font(kind, family, size, weight, italic))
                if size.is_finite()
                    && (1.0..=512.0).contains(&size)
                    && matches!(weight, 400 | 700)
                    && (if enabled("modal") {
                        kind == "select"
                    } else {
                        matches!(kind.as_str(), "input" | "change")
                    }) =>
            {
                let has_part = |part| {
                    !node.props.contains_key("parts")
                        || text("parts").split_whitespace().any(|p| p == part)
                };
                let mut props = vec![Prop::val("family", family)];
                if has_part("size") {
                    props.push(Prop::val("size", size.to_string()));
                }
                if has_part("style") {
                    props.push(Prop::val("weight", weight.to_string()));
                    if italic {
                        props.push(Prop::flag("italic"));
                    }
                    let style = match (weight, italic) {
                        (700, true) => "Bold Italic",
                        (700, false) => "Bold",
                        (_, true) => "Italic",
                        _ => "Regular",
                    };
                    props.push(Prop::val("style", style));
                }
                (EventKind::from_wire(kind), props)
            }
            ("file-view" | "file-browser", Action::Files(kind, paths, name)) => {
                // What a guest has in its own sandbox has a path there.
                let valid = |s: &str| {
                    (s.starts_with("byo-file://") || s.starts_with("/workspace/files"))
                        && !s.split('/').any(|part| part == "..")
                        && !s.chars().any(char::is_control)
                };
                let props = match kind.as_str() {
                    "open" if valid(&paths) => vec![Prop::val("path", paths)],
                    "navigate" if valid(&paths) => {
                        vec![Prop::val("path", paths), Prop::val("name", name)]
                    }
                    "select"
                        if (paths.is_empty() || paths.split('\n').all(valid))
                            && (enabled("multiple") || !paths.contains('\n')) =>
                    {
                        vec![Prop::val("paths", paths)]
                    }
                    _ => return None,
                };
                (EventKind::from_wire(kind), props)
            }
            ("media-view", Action::Media(state, position, duration, error))
                if position.is_finite()
                    && position >= 0.
                    && duration.is_finite()
                    && duration >= 0. =>
            {
                let mut props = vec![Prop::val("position", position.to_string())];
                if state == "position" && listens("position") {
                    (EventKind::from_wire("position"), props)
                } else if listens("state")
                    && matches!(
                        state.as_str(),
                        "loading" | "playing" | "paused" | "ended" | "error"
                    )
                {
                    if state == "error" {
                        props.push(Prop::val("error", error));
                    }
                    props.push(Prop::val("state", state));
                    props.push(Prop::val("duration", duration.to_string()));
                    props.push(Prop::val("path", text("path")));
                    (EventKind::from_wire("state"), props)
                } else {
                    return None;
                }
            }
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
            ("text-field", Action::RichInput(value, spans, paragraphs))
                if enabled("rich") && !enabled("read-only") =>
            {
                (
                    EventKind::Input,
                    vec![
                        Prop::val("value", value),
                        Prop::val("spans", spans),
                        Prop::val("paragraphs", paragraphs),
                    ],
                )
            }
            ("text-field", Action::Format(paragraph, styles, link))
                if enabled("rich") && listens("format") =>
            {
                let mut props = vec![Prop::val("paragraph", paragraph), Prop::val("link", link)];
                for name in ["bold", "italic", "underline", "strike", "code"] {
                    if styles.iter().any(|style| style == name) {
                        props.push(Prop::flag(name));
                    }
                }
                (EventKind::from_wire("format"), props)
            }
            ("text-field", Action::Input(_) | Action::Change(_)) if enabled("read-only") => {
                return None;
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
