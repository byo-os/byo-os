//! Menus and dialogs that the platform shows, with all that is in them, and what it plays and does: `native-menu`, `native-dialog`,
//! `native-player` and `native-task` objects. They have no place in our layout.

use std::collections::BTreeMap;

use bevy::prelude::*;

use super::collect::{Known, is_same};
use super::scene::{Dialog, Menu, MenuItem, NodeId, Player};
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
    let is_ours = |n: &ByoNode| {
        // A window says which ones of apps it is for.
        let kinds = [
            "native-menu",
            "native-dialog",
            "native-item",
            "native-player",
            "native-task",
            "media-player",
            "native-window",
        ];
        kinds.contains(&n.kind.as_str())
    };
    // All have to be read, or they would be there the next time.
    let has_gone = gone.read().count() > 0;
    if !has_gone && new_windows.is_empty() && !changed.iter().any(is_ours) {
        return;
    }
    let mut found = BTreeMap::new();
    let mut dialogs = BTreeMap::new();
    let mut players = BTreeMap::new();
    let mut playing = BTreeMap::new();
    let mut tasks = BTreeMap::new();
    for (entity, node, props) in &all {
        if node.kind == "native-dialog" {
            let said = |name: &str| props.0.get(name).map(String::as_str);
            let parent = said("parent");
            let window = windows.iter().find(|w| {
                let of = all.get(w.object).ok().and_then(|(_, _, p)| p.0.get("for"));
                of.is_some_and(|of| of.split(' ').any(|id| Some(id) == parent))
            });
            let dialog = Dialog {
                id: entity.to_bits(),
                window: window.map(|w| w.object.to_bits()),
                kind: said("kind").unwrap_or("alert").to_owned(),
                props: told(&props.0),
                items: items(&nodes, node, 1),
            };
            dialogs.insert(dialog.id, dialog);
            continue;
        }
        let kind = match node.kind.as_str() {
            "native-player" => Some(&mut players),
            "native-task" => Some(&mut tasks),
            "media-player" => Some(&mut playing),
            _ => None,
        };
        if let Some(kind) = kind {
            let player = Player {
                id: entity.to_bits(),
                name: node.id.clone().unwrap_or_default(),
                props: props.0.clone(),
            };
            kind.insert(player.id, player);
            continue;
        }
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
            props: told(&props.0),
            items: items(&nodes, node, DEPTH),
        };
        found.insert(menu.id, menu);
    }
    let known = &mut *known;
    let (menus, gone) = (&mut known.frame.menus, &mut known.frame.menus_gone);
    keep(&mut known.menus, found, menus, gone);
    let (new, gone) = (&mut known.frame.dialogs, &mut known.frame.dialogs_gone);
    keep(&mut known.dialogs, dialogs, new, gone);
    let (new, gone) = (&mut known.frame.players, &mut known.frame.players_gone);
    keep(&mut known.players, players, new, gone);
    let (new, gone) = (&mut known.frame.playing, &mut known.frame.playing_gone);
    keep(&mut known.playing, playing, new, gone);
    let (new, gone) = (&mut known.frame.tasks, &mut known.frame.tasks_gone);
    keep(&mut known.tasks, tasks, new, gone);
}

/// The props of something that the platform draws. Platforms only know some of the names that an icon can have.
pub fn told(props: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    let mut props = props.clone();
    for name in ["icon", "icons"] {
        if let Some(icons) = props.get_mut(name) {
            let lines = icons.split('\n').map(byo_symbols::spelled_out);
            *icons = lines.collect::<Vec<_>>().join("\n");
        }
    }
    props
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
            props: told(&props.0),
            items: items(nodes, node, depth - 1),
        })
        .collect()
}

/// Have exactly these, and say which of them are new or different, and which have gone.
fn keep<T: Clone + PartialEq>(
    known: &mut BTreeMap<NodeId, T>,
    found: BTreeMap<NodeId, T>,
    new: &mut Vec<T>,
    gone: &mut Vec<NodeId>,
) {
    gone.extend(known.keys().filter(|id| !found.contains_key(id)));
    let changed = found.iter().filter(|(id, one)| known.get(id) != Some(one));
    new.extend(changed.map(|(_, one)| one.clone()));
    *known = found;
}
