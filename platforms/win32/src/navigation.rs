//! Project responsive panes onto a layout-only copy. Hidden routes and
//! virtual rows stay in the authoritative tree with their app state intact.
use super::*;
use byo::tree::{ObjectTree, props_to_map};
use byo_runtime::navigation::{Navigation, SPLIT_WIDTH, sidebar_id};

pub fn project(tree: &ObjectTree, width: f32) -> std::borrow::Cow<'_, ObjectTree> {
    let mut layout = std::borrow::Cow::Borrowed(tree);
    let add = |copy: &mut ObjectTree, n: &Node, extra: &str| {
        let class = format!("{} {extra}", prop(n, "class"));
        copy.patch(&n.id, &props_to_map(&[byo::Prop::val("class", class)]), &[]);
    };
    for node in tree.objects_of_type("navigation-view") {
        let copy = layout.to_mut();
        let nav = Navigation::for_view(node, width >= SPLIT_WIDTH as f32);
        let sidebar = sidebar_id(&node.id);
        for child in node.children.iter().filter_map(|id| tree.get(id)) {
            let side = child.id == sidebar;
            if !(if side { nav.sidebar } else { nav.content }) {
                copy.destroy(&child.id);
            } else if side {
                add(copy, child, "flex-1 flex-col min-w-0");
            }
        }
        if nav.back {
            add(copy, node, "pt-10");
            copy.patch(&node.id, &props_to_map(&[byo::Prop::flag("win-back")]), &[]);
        }
    }
    for list in tree.objects_of_type("list-view") {
        for item in &list.children {
            layout.to_mut().destroy(item);
        }
    }
    layout
}
