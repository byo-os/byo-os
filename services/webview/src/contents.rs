//! What is written on a page, and what can be pressed there, for programs that can't see pictures.
//!
//! The engine has a tree of it for screen readers. It writes that into memory of its own, which `engine/tree.schema`
//! describes. All of it comes from a page, so it is only data, and can be anything.

use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use byo::Prop;
use byo_kit::out::{flag, val};
use serde_json::json;

use crate::hub;
use crate::platform;
use crate::record;
use crate::wire::{Kind, Reader, Schema, Value};

pub const SCHEMA: &str = include_str!("../engine/tree.schema");

/// A tree can be so large. Where each letter is takes most of it.
const LARGEST: u64 = 12 * 1024 * 1024;
/// So much of it is told.
const MOST_NODES: usize = 3000;
const LONGEST: usize = 500;
const DEEPEST: usize = 200;

/// Those that only say again what the page has for layout
const PLAIN: [&str; 7] = [
    "",
    "generic",
    "none",
    "presentation",
    "paragraph",
    "group",
    "document",
];

/// All nodes, with their places in pixels of CSS in what is seen of the page
#[derive(Debug, Default)]
pub struct Tree {
    nodes: Vec<Value>,
    places: HashMap<i128, [f64; 4]>,
}

fn int(node: &Value, name: &str) -> i128 {
    match node.get(name) {
        Value::Int(n) => *n,
        _ => 0,
    }
}

fn schema() -> &'static Schema {
    static ALL: OnceLock<Schema> = OnceLock::new();
    ALL.get_or_init(hub::schema)
}

impl Tree {
    /// From `view_accessibility_tree_received`
    pub fn read(message: &Value) -> Option<Self> {
        let data = message.get("tree").get("field0").get("data");
        let Value::File(file) = data.get("file") else {
            return None;
        };
        let size = data.get("size").id();
        if size > LARGEST {
            return None;
        }
        Self::parse(&platform::contents(file, size))
    }

    fn parse(bytes: &[u8]) -> Option<Self> {
        let kind = Kind::Named("WebView::AccessibilityTree".into());
        let tree = Reader::new(bytes, Vec::new()).value(schema(), &kind);
        let tree = tree
            .inspect_err(|e| tracing::warn!("what is on a page can't be read: {e:?}"))
            .ok()?;
        let Value::List(nodes) = tree.get("nodes").clone() else {
            return None;
        };
        Some(Self::new(nodes))
    }

    fn new(nodes: Vec<Value>) -> Self {
        let mut tree = Self::default();
        // Parents come before what is in them, and places are relative to them.
        let mut origins: HashMap<i128, (f64, f64)> = HashMap::new();
        for node in &nodes {
            let around = origins.get(&int(node, "parent_id")).copied();
            let (left, top) = around.unwrap_or_default();
            let bounds = node.get("bounds");
            let [x, y, width, height] =
                ["x", "y", "width", "height"].map(|n| bounds.get(n).number());
            let id = int(node, "id");
            if [x, y, width, height] == [0.0; 4] {
                origins.insert(id, (left, top));
                continue;
            }
            origins.insert(id, (left + x, top + y));
            tree.places.insert(id, [left + x, top + y, width, height]);
        }
        tree.nodes = nodes;
        tree
    }

    /// Left, top, width and height, with `zoom` of the page
    pub fn place(&self, id: i64, zoom: f64) -> Option<[f64; 4]> {
        self.places.get(&id.into()).map(|p| p.map(|n| n * zoom))
    }

    /// All that someone would notice, as a list in JSON, and whether there is more
    pub fn list(&self) -> (String, bool) {
        let all = self.nodes.iter().map(|n| (int(n, "id"), n));
        let all: HashMap<i128, &Value> = all.collect();
        let mut found = Vec::new();
        let mut seen = HashSet::new();
        // What is still to be looked at, with how deep it is, how far to the right it is shown, and what was said
        // around it already
        let root = self.nodes.iter().find(|n| int(n, "parent_id") == -1);
        let mut left: Vec<(i128, usize, usize, String)> = root
            .map(|r| (int(r, "id"), 0, 0, String::new()))
            .into_iter()
            .collect();
        while let Some((id, depth, level, said)) = left.pop() {
            let Some(node) = all.get(&id).filter(|_| seen.insert(id)) else {
                continue;
            };
            if found.len() == MOST_NODES {
                return (json!(found).to_string(), true);
            }
            let (mut level, mut said) = (level, said);
            if let Some(shown) = shown(node, level, &said) {
                said = node.get("name").text();
                found.push(shown);
                level += 1;
            }
            // What is typed into it is secret.
            if depth < DEEPEST && !node.get("is_password").flag() {
                let inner = node.get("child_ids").list().iter().rev();
                left.extend(inner.filter_map(|c| match c {
                    Value::Int(c) => Some((*c, depth + 1, level, said.clone())),
                    _ => None,
                }));
            }
        }
        (json!(found).to_string(), false)
    }
}

/// What to answer to `?page-contents`: all of it, or where one `node` is
pub fn answer(tree: Option<&Tree>, node: Option<i64>, zoom: f64) -> Vec<Prop> {
    let Some(tree) = tree else {
        return vec![val("error", "failed")];
    };
    let Some(node) = node else {
        let (list, has_more) = tree.list();
        let mut props = vec![val("nodes", list)];
        props.extend(has_more.then(|| flag("more")));
        return props;
    };
    match tree.place(node, zoom) {
        Some(place) => ["x", "y", "width", "height"]
            .into_iter()
            .zip(place)
            .map(|(name, n)| val(name, format!("{n:.1}")))
            .collect(),
        None => vec![val("error", "not-found")],
    }
}

/// What to ask the engine for, so that it sends a tree. With `reveal`, the page scrolls to the node before.
pub fn questions(node: Option<i64>, reveal: bool) -> Vec<(&'static str, Value)> {
    let scroll = node.filter(|_| reveal).map(|node| {
        let what = record! { node_id: node, action: "scroll_into_view" };
        ("view_perform_accessibility_action", what)
    });
    let all = ("view_request_accessibility_tree", record! {});
    scroll.into_iter().chain([all]).collect()
}

/// What to say about a node, if that is anything new. `said` is the name of what it is in.
fn shown(node: &Value, level: usize, said: &str) -> Option<serde_json::Value> {
    let cut = |text: String| text.chars().take(LONGEST).collect::<String>();
    let (role, name) = (node.get("role").text(), node.get("name").text());
    let (role, name) = (role.trim(), name.trim());
    let details = node.get("details");
    let is_secret = node.get("is_password").flag();
    let is_field = node.get("is_editable").flag();
    let is_plain = PLAIN.contains(&role) || role.contains("text leaf") || role == "text";
    if is_plain && !is_field && !is_secret && (name.is_empty() || said.contains(name)) {
        return None;
    }
    let role = match is_plain || role.is_empty() {
        true if is_field || is_secret => "textbox",
        true => "text",
        false => role,
    };
    let mut one = json!({ "id": int(node, "id") as i64, "level": level, "role": role, "name": cut(name.to_owned()) });
    let value = details.get("value").text();
    if !is_secret && !value.is_empty() {
        one["value"] = cut(value).into();
    }
    let url = details.get("url").text();
    if !url.is_empty() {
        one["url"] = cut(url).into();
    }
    let mut state = Vec::new();
    for (name, word) in [
        ("is_focused", "focused"),
        ("is_disabled", "disabled"),
        ("is_selected", "selected"),
        ("is_read_only", "read-only"),
        ("is_required", "required"),
        ("is_invalid", "invalid"),
        ("is_password", "password"),
    ] {
        if node.get(name).flag() {
            state.push(word);
        }
    }
    let words = [
        ("checked_state", ["", "unchecked", "checked", "mixed"]),
        ("expanded_state", ["", "collapsed", "expanded", ""]),
        ("pressed_state", ["", "not pressed", "pressed", "mixed"]),
    ];
    for (name, words) in words {
        let word = words
            .get(node.get(name).id() as usize)
            .copied()
            .unwrap_or("");
        state.extend((!word.is_empty()).then_some(word));
    }
    if !state.is_empty() {
        one["state"] = state.join(", ").into();
    }
    Some(one)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::Writer;

    fn node(id: i64, parent: i64, children: &[i64], role: &str, name: &str, y: i32) -> Value {
        let children: Vec<Value> = children.iter().map(|c| (*c).into()).collect();
        record! {
            id: id, parent_id: parent, child_ids: children, role: role, name: name,
            bounds: record! {
                x: 10, y: y, width: 100, height: 20,
            },
        }
    }

    fn with(node: Value, more: Value) -> Value {
        let (Value::Record(mut fields), Value::Record(more)) = (node, more) else {
            panic!("no records");
        };
        fields.extend(more);
        Value::Record(fields)
    }

    fn page() -> Vec<Value> {
        let secret =
            record! { is_password: true, is_editable: true, details: record! { value: "hunter2" } };
        let link = record! { details: record! { url: "https://a.org/" } };
        vec![
            node(1, -1, &[2, 4, 6, 8], "document", "Title", 0),
            node(2, 1, &[3], "heading", "Hello", 5),
            node(3, 2, &[], "text leaf", "Hello", 1),
            with(node(4, 1, &[5], "link", "Go on", 30), link),
            node(5, 4, &[], "text leaf", "on", 2),
            with(node(6, 1, &[7], "textbox", "Secret", 60), secret),
            node(7, 6, &[], "text leaf", "hunter2", 0),
            with(
                node(8, 1, &[1, 8, 99], "checkbox", "Agree", 90),
                record! { checked_state: 2 },
            ),
        ]
    }

    #[test]
    fn what_is_on_a_page() {
        // As the engine writes it
        let kind = Kind::Named("WebView::AccessibilityTree".into());
        let mut writer = Writer::default();
        let all = record! { nodes: page() };
        writer.value(schema(), &kind, &all).unwrap();
        let tree = Tree::parse(&writer.bytes).unwrap();

        let (list, has_more) = tree.list();
        assert!(!has_more && !list.contains("hunter2"), "{list}");
        let list: serde_json::Value = serde_json::from_str(&list).unwrap();
        let ids: Vec<i64> = list
            .as_array()
            .unwrap()
            .iter()
            .map(|n| n["id"].as_i64().unwrap())
            .collect();
        // Nothing is said twice, and nothing goes around in circles.
        assert_eq!(ids, [1, 2, 4, 6, 8]);
        assert_eq!(list[2]["url"], "https://a.org/");
        assert_eq!(list[3]["state"], "password");
        assert_eq!(list[4]["state"], "checked");
        // Places are in others.
        assert_eq!(tree.place(5, 2.0), Some([60.0, 64.0, 200.0, 40.0]));
        assert_eq!(tree.place(50, 1.0), None);

        for length in 0..writer.bytes.len() {
            assert!(Tree::parse(&writer.bytes[..length]).is_none());
        }
    }
}
