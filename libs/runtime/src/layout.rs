//! Optional flex layout for hosts without a CSS engine. Coordinates are
//! relative to the parent, in logical pixels. The host measures leaf widgets.

use byo::tree::{ObjectState, ObjectTree, PropValue};
use std::collections::HashMap;
use taffy::prelude::*;
pub use taffy::{
    TaffyError,
    prelude::{AvailableSpace, Layout, Size},
};

fn percentage(token: &str) -> Option<f32> {
    let n = token
        .strip_prefix('[')?
        .strip_suffix("%]")?
        .parse::<f32>()
        .ok()?;
    n.is_finite().then_some(n / 100.)
}

fn spacing(token: &str) -> Option<f32> {
    if token == "px" {
        return Some(1.);
    }
    let n = match token.strip_prefix('[').and_then(|s| s.strip_suffix("px]")) {
        Some(px) => px.parse::<f32>().ok()?,
        None => token.parse::<f32>().ok()? * 4.0,
    };
    (n.is_finite() && n >= 0.0).then_some(n)
}

fn style(node: &ObjectState) -> Style {
    let classes = match node.props.get("class") {
        Some(PropValue::Str(s)) => s.as_str(),
        _ => "",
    };
    style_for(classes, |key| match node.props.get(key) {
        Some(PropValue::Str(value)) => Some(value.as_str()),
        _ => None,
    })
}

/// Share the class and inline length interpretation with hosts that measure
/// one flex container at a time (for example SwiftUI's Layout protocol).
pub fn style_for<'a>(classes: &str, get: impl Fn(&str) -> Option<&'a str>) -> Style {
    let mut style = Style::default();
    for token in classes.split_ascii_whitespace() {
        match token {
            "flex-col" => style.flex_direction = FlexDirection::Column,
            "flex-row" => style.flex_direction = FlexDirection::Row,
            "inset-0" => style.inset = length(0.0),
            "flex-wrap" => style.flex_wrap = FlexWrap::Wrap,
            "absolute" => style.position = Position::Absolute,
            "grow" => style.flex_grow = 1.0,
            "items-start" => style.align_items = Some(AlignItems::FLEX_START),
            "items-stretch" => style.align_items = Some(AlignItems::STRETCH),
            "justify-start" => style.justify_content = Some(JustifyContent::FLEX_START),
            "justify-around" => style.justify_content = Some(JustifyContent::SPACE_AROUND),
            "justify-evenly" => style.justify_content = Some(JustifyContent::SPACE_EVENLY),
            "shrink-0" => style.flex_shrink = 0.0,
            "items-center" => style.align_items = Some(AlignItems::CENTER),
            "items-end" => style.align_items = Some(AlignItems::FLEX_END),
            "justify-center" => style.justify_content = Some(JustifyContent::CENTER),
            "justify-end" => style.justify_content = Some(JustifyContent::FLEX_END),
            "justify-between" => style.justify_content = Some(JustifyContent::SPACE_BETWEEN),
            "hidden" => style.display = Display::None,
            "w-full" => style.size.width = percent(1.0),
            "h-full" => style.size.height = percent(1.0),
            "flex-1" => {
                style.flex_grow = 1.0;
                style.flex_basis = percent(0.0);
            }
            _ => {
                // Margins may pull a scroll view into a padded container, or
                // absorb remaining space before a trailing button or badge.
                if let Some((axis, raw)) = token.trim_start_matches('-').split_once('-')
                    && matches!(axis, "m" | "mx" | "my" | "mt" | "mr" | "mb" | "ml")
                {
                    let sign = if token.starts_with('-') { -1. } else { 1. };
                    let margin: LengthPercentageAuto = if raw == "auto" && sign > 0. {
                        auto()
                    } else if let Some(px) = spacing(raw) {
                        length(px * sign)
                    } else if let Some(ratio) = percentage(raw) {
                        percent(ratio * sign)
                    } else {
                        continue;
                    };
                    if matches!(axis, "m" | "mx" | "ml") {
                        style.margin.left = margin;
                    }
                    if matches!(axis, "m" | "mx" | "mr") {
                        style.margin.right = margin;
                    }
                    if matches!(axis, "m" | "my" | "mt") {
                        style.margin.top = margin;
                    }
                    if matches!(axis, "m" | "my" | "mb") {
                        style.margin.bottom = margin;
                    }
                    continue;
                }
                let mut sized = false;
                for (prefix, axis) in [
                    ("min-w-", &mut style.min_size.width),
                    ("min-h-", &mut style.min_size.height),
                    ("max-w-", &mut style.max_size.width),
                    ("max-h-", &mut style.max_size.height),
                ] {
                    if let Some(raw) = token.strip_prefix(prefix) {
                        if raw == "full" {
                            *axis = percent(1.);
                        } else if let Some(px) = spacing(raw) {
                            *axis = length(px);
                        } else if let Some(ratio) = percentage(raw).filter(|n| *n >= 0.) {
                            *axis = percent(ratio);
                        }
                        sized = true;
                        break;
                    }
                }
                if sized {
                    continue;
                }
                let Some((key, value)) = token.split_once('-') else {
                    continue;
                };
                if let Some(ratio) = percentage(value) {
                    match key {
                        "w" if ratio >= 0. => style.size.width = percent(ratio),
                        "h" if ratio >= 0. => style.size.height = percent(ratio),
                        "left" => style.inset.left = percent(ratio),
                        "right" => style.inset.right = percent(ratio),
                        "top" => style.inset.top = percent(ratio),
                        "bottom" => style.inset.bottom = percent(ratio),
                        _ => {}
                    }
                    continue;
                }
                let Some(px) = spacing(value) else { continue };
                match key {
                    "w" => style.size.width = length(px),
                    "h" => style.size.height = length(px),
                    "pl" => style.padding.left = length(px),
                    "pr" => style.padding.right = length(px),
                    "left" => style.inset.left = length(px),
                    "top" => style.inset.top = length(px),
                    "right" => style.inset.right = length(px),
                    "bottom" => style.inset.bottom = length(px),
                    "gap" => style.gap = length(px),
                    "p" => style.padding = length(px),
                    "px" => {
                        style.padding.left = length(px);
                        style.padding.right = length(px);
                    }
                    "py" => {
                        style.padding.top = length(px);
                        style.padding.bottom = length(px);
                    }
                    "pb" => style.padding.bottom = length(px),
                    "pt" => style.padding.top = length(px),
                    _ => {}
                }
            }
        }
    }
    // BYO uses percentages for each keypad cell so the same tree reflows.
    for key in ["left", "top", "right", "bottom", "width", "height"] {
        let Some(raw) = get(key) else {
            continue;
        };
        let ratio = raw.ends_with('%');
        let value = raw
            .strip_suffix('%')
            .or_else(|| raw.strip_suffix("px"))
            .unwrap_or(raw);
        let Ok(n) = value.parse::<f32>() else {
            continue;
        };
        if !n.is_finite() || n < 0.0 && matches!(key, "width" | "height") {
            continue;
        }
        match key {
            "left" => style.inset.left = if ratio { percent(n / 100.) } else { length(n) },
            "top" => style.inset.top = if ratio { percent(n / 100.) } else { length(n) },
            "right" => style.inset.right = if ratio { percent(n / 100.) } else { length(n) },
            "bottom" => style.inset.bottom = if ratio { percent(n / 100.) } else { length(n) },
            "width" => style.size.width = if ratio { percent(n / 100.) } else { length(n) },
            "height" => style.size.height = if ratio { percent(n / 100.) } else { length(n) },
            _ => unreachable!(),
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

#[test]
fn shrink_popover_with_percent_limit() {
    let style = style_for("w-[600px] max-w-[94%] min-h-0", |_| None);
    assert_eq!(style.size.width, length(600.0));
    assert_eq!(style.max_size.width, percent(0.94));
    assert_eq!(style.min_size.height, length(0.0));
}

#[test]
fn percentage_sizes_and_offsets() {
    let bar = style_for("w-px h-[65%] left-[37.5%] top-[-10%]", |_| None);
    assert_eq!(bar.size.width, length(1.));
    assert_eq!(bar.size.height, percent(0.65));
    assert_eq!(bar.inset.left, percent(0.375));
    assert_eq!(bar.inset.top, percent(-0.1));
    let level = style_for("h-px w-[150%] h-[-2%] w-[NaN%]", |_| None);
    assert_eq!(level.size.width, percent(1.5));
    assert_eq!(level.size.height, length(1.));
}
