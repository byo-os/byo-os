//! Menus that the platform shows, with all that is in them: `native-menu` objects. They have no place in our layout.

use std::collections::BTreeMap;

use bevy::prelude::*;

use super::collect::{Known, is_same};
use super::scene::{Menu, MenuItem, NodeId};
use crate::native::{NativeProps, WindowOf};
use crate::tree::ByoNode;

/// How deep menus can be in each other
const DEPTH: u32 = 16;

type Nodes<'w, 's> = Query<'w, 's, (&'static ByoNode, &'static NativeProps)>;

/// Last system, before the frame is taken: what has changed in them
#[allow(clippy::type_complexity)]
pub fn collect(
    mut known: ResMut<Known>,
    nodes: Nodes,
    all: Query<(Entity, &ByoNode, &NativeProps)>,
    windows: Query<&WindowOf>,
    new_windows: Query<(), Changed<WindowOf>>,
    changed: Query<
        &ByoNode,
        (
            With<NativeProps>,
            Or<(Changed<NativeProps>, Changed<ByoNode>)>,
        ),
    >,
    mut gone: RemovedComponents<NativeProps>,
) {
    let is_ours = |n: &ByoNode| matches!(n.kind.as_str(), "native-menu" | "native-item");
    // All have to be read, or they would be there the next time.
    let has_gone = gone.read().count() > 0;
    if !has_gone && new_windows.is_empty() && !changed.iter().any(is_ours) {
        return;
    }
    let mut found = BTreeMap::new();
    for (entity, node, props) in &all {
        if node.kind != "native-menu" {
            continue;
        }
        let said = node.screen.as_deref();
        let window = match said {
            Some(said) => windows.iter().find(|w| is_same(said, &w.screen)),
            None => windows.iter().next(),
        };
        // It comes once its window is there.
        let Some(window) = window else {
            continue;
        };
        let side = |name| props.number(name).unwrap_or(0.0);
        let menu = Menu {
            id: entity.to_bits(),
            window: window.object.to_bits(),
            is_bar: props.has("bar"),
            at: [side("x"), side("y"), side("width"), side("height")],
            props: props.0.clone(),
            items: items(&nodes, node, DEPTH),
        };
        found.insert(menu.id, menu);
    }
    known.keep_menus(found);
}

fn items(nodes: &Nodes, of: &ByoNode, depth: u32) -> Vec<MenuItem> {
    if depth == 0 {
        return Vec::new();
    }
    let children = of.children.iter();
    let children = children.filter_map(|c| Some((*c, nodes.get(*c).ok()?)));
    children
        .filter(|(_, (node, _))| node.kind == "native-item")
        .map(|(entity, (node, props))| MenuItem {
            id: entity.to_bits(),
            props: props.0.clone(),
            items: items(nodes, node, depth - 1),
        })
        .collect()
}

impl Known {
    /// Have exactly these, and say which of them are new or different.
    fn keep_menus(&mut self, new: BTreeMap<NodeId, Menu>) {
        let gone = self.menus.keys().filter(|id| !new.contains_key(id));
        self.frame.menus_gone.extend(gone);
        let changed = new.values().filter(|m| self.menus.get(&m.id) != Some(m));
        self.frame.menus.extend(changed.cloned());
        self.menus = new;
    }
}
