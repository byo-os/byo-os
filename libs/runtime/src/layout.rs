//! Optional flex layout for hosts without a CSS engine. Coordinates are
//! relative to the parent, in logical pixels. The host measures leaf widgets.

use byo::tree::{ObjectState, ObjectTree, PropValue};
use std::collections::HashMap;
use taffy::prelude::*;
pub use taffy::{
    TaffyError,
    prelude::{AvailableSpace, Layout, Size},
};

fn spacing(token: &str) -> Option<f32> {
    let n = token.parse::<f32>().ok()? * 4.0;
    (n.is_finite() && n >= 0.0).then_some(n)
}

fn style(node: &ObjectState) -> Style {
    let mut style = Style::default();
    let Some(PropValue::Str(classes)) = node.props.get("class") else {
        return style;
    };
    for token in classes.split_ascii_whitespace() {
        match token {
            "flex-col" => style.flex_direction = FlexDirection::Column,
            "flex-row" => style.flex_direction = FlexDirection::Row,
            "hidden" => style.display = Display::None,
            "w-full" => style.size.width = percent(1.0),
            "h-full" => style.size.height = percent(1.0),
            "flex-1" => {
                style.flex_grow = 1.0;
                style.flex_basis = percent(0.0);
            }
            _ => {
                let Some((key, value)) = token.split_once('-') else {
                    continue;
                };
                let Some(px) = spacing(value) else { continue };
                match key {
                    "w" => style.size.width = length(px),
                    "h" => style.size.height = length(px),
                    "gap" => style.gap = length(px),
                    "p" => style.padding = length(px),
                    _ => {}
                }
            }
        }
    }
    style
}

/// Lay out a single window at its actual content size. A missing window
/// produces no boxes. Each call also works after a resize without a BYO batch.
pub fn compute(
    tree: &ObjectTree,
    window: &str,
    viewport: Size<f32>,
    mut measure: impl FnMut(&ObjectState, Size<Option<f32>>, Size<AvailableSpace>) -> Size<f32>,
) -> Result<HashMap<String, Layout>, TaffyError> {
    let Some(root) = tree.get(&window.to_owned()) else {
        return Ok(HashMap::new());
    };
    let mut nodes = vec![root];
    let mut i = 0;
    while i < nodes.len() {
        let parent = nodes[i];
        nodes.extend(parent.children.iter().filter_map(|id| tree.get(id)));
        i += 1;
    }

    // Build children first, keeping BYO child order even after moves.
    let mut layout = TaffyTree::new();
    let mut ids = HashMap::new();
    for node in nodes.into_iter().rev() {
        let mut style = style(node);
        if node.id == window {
            style.size = viewport.map(length);
        }
        let id = if node.children.is_empty() {
            layout.new_leaf_with_context(style, node)?
        } else {
            let children: Vec<_> = node.children.iter().map(|id| ids[id]).collect();
            layout.new_with_children(style, &children)?
        };
        ids.insert(node.id.clone(), id);
    }

    layout.compute_layout_with_measure(
        ids[window],
        viewport.map(AvailableSpace::Definite),
        |inputs, _, context, style| {
            taffy::compute_leaf_layout(
                inputs,
                style,
                |_, _| 0.0,
                |known, space| {
                    context
                        .as_deref()
                        .map_or(Size::ZERO, |node| measure(node, known, space))
                },
            )
        },
    )?;
    ids.into_iter()
        .map(|(id, key)| Ok((id, *layout.layout(key)?)))
        .collect()
}
