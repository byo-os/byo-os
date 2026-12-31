//! One native Layout proposal. Intrinsic measurements include widget padding.
use taffy::TaffyError;
// Keep the portable runtime's CSS vocabulary and Taffy's actual flex algorithm.
use serde_json::Value;
use std::ffi::{CStr, c_char};
use taffy::prelude::*;

#[repr(C)]
pub struct AppleBox {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

// One shallow tree per SwiftUI Layout cache. Changing native measurements
// invalidates those leaves and their parent while preserving sibling caches.
pub struct FlexTree {
    tree: TaffyTree<Size<f32>>,
    root: NodeId,
    children: Vec<NodeId>,
}
impl FlexTree {
    fn new(styles: &[Value]) -> Result<Self, TaffyError> {
        let mut tree = TaffyTree::with_capacity(styles.len());
        let mut children = Vec::with_capacity(styles.len() - 1);
        let style = |v: &Value| {
            let mut style =
                byo_runtime::layout::style_for(v["class"].as_str().unwrap_or(""), |key| {
                    v[key].as_str()
                });
            // The SwiftUI wrapper applies padding on both intrinsic and final passes.
            style.padding = length(0.);
            style
        };

        for spec in &styles[1..] {
            children.push(tree.new_leaf(style(spec))?);
        }
        let mut parent = style(&styles[0]);
        parent.size = auto();
        parent.min_size = length(0.);
        parent.position = Position::Relative;
        parent.inset = auto();
        // The enclosing container already applied this box’s own margins.
        parent.margin = length(0.);
        let root = tree.new_with_children(parent, &children)?;

        Ok(Self {
            tree,
            root,
            children,
        })
    }
    fn solve(&mut self, boxes: &mut [AppleBox]) -> Result<(), TaffyError> {
        let tree = &mut self.tree;
        let root = self.root;
        let children = &self.children;
        let proposal = |x: f64| {
            if x.is_finite() && x >= 0. {
                Some(x.min(1e7) as f32)
            } else {
                None
            }
        };
        let size = Size {
            width: proposal(boxes[0].width),
            height: proposal(boxes[0].height),
        };

        for (&id, bounds) in children.iter().zip(&boxes[1..]) {
            let ideal = Size {
                width: proposal(bounds.width).unwrap_or(0.),
                height: proposal(bounds.height).unwrap_or(0.),
            };
            if tree.get_node_context(id) != Some(&ideal) {
                tree.set_node_context(id, Some(ideal))?;
            }
        }
        let proposed = size.map(|s| s.map_or(auto(), length));
        if tree.style(root)?.size != proposed {
            let mut parent = tree.style(root)?.clone();
            parent.size = proposed;
            tree.set_style(root, parent)?;
        }
        tree.compute_layout_with_measure(
            root,
            size.map(|v| v.map_or(AvailableSpace::MaxContent, AvailableSpace::Definite)),
            |inputs, _, context, style| {
                taffy::compute_leaf_layout(
                    inputs,
                    style,
                    |_, _| 0.,
                    |known, _| {
                        let ideal = context.as_deref().copied().unwrap_or(Size::ZERO);
                        Size {
                            width: known.width.unwrap_or(ideal.width),
                            height: known.height.unwrap_or(ideal.height),
                        }
                    },
                )
            },
        )?;
        for (b, id) in boxes
            .iter_mut()
            .zip(std::iter::once(root).chain(children.iter().copied()))
        {
            let result = tree.layout(id)?;
            b.x = result.location.x.into();
            b.y = result.location.y.into();
            b.width = result.size.width.into();
            b.height = result.size.height.into();
        }
        Ok(())
    }
}

/// # Safety
/// Styles must be a NUL-terminated JSON array, parent first.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn apple_flex_new(styles: *const c_char) -> *mut FlexTree {
    if styles.is_null() {
        return std::ptr::null_mut();
    }
    std::panic::catch_unwind(|| {
        let bytes = unsafe { CStr::from_ptr(styles) }.to_bytes();
        let styles = serde_json::from_slice::<Vec<Value>>(bytes).ok()?;
        if styles.is_empty() {
            return None;
        }
        Some(Box::into_raw(Box::new(FlexTree::new(&styles).ok()?)))
    })
    .ok()
    .flatten()
    .unwrap_or(std::ptr::null_mut())
}

/// # Safety
/// Release a tree from apple_flex_new once, after its last layout.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn apple_flex_free(tree: *mut FlexTree) {
    if !tree.is_null() {
        drop(unsafe { Box::from_raw(tree) });
    }
}

/// # Safety
/// Both the tree and the count boxes must be exclusively borrowed for this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn apple_layout(
    tree: *mut FlexTree,
    boxes: *mut AppleBox,
    count: usize,
) -> bool {
    if tree.is_null() || boxes.is_null() {
        return false;
    }
    std::panic::catch_unwind(|| {
        let tree = unsafe { &mut *tree };
        if tree.children.len() + 1 != count {
            return false;
        }
        tree.solve(unsafe { std::slice::from_raw_parts_mut(boxes, count) })
            .is_ok()
    })
    .unwrap_or(false)
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn bounds(w: f64, h: f64) -> AppleBox {
        AppleBox {
            x: 0.,
            y: 0.,
            width: w,
            height: h,
        }
    }
    #[test]
    fn sheet_scroll_bleeds_into_padding_and_actions_stay_at_the_bottom() {
        let specs = [
            json!({"class":"flex-col -mx-[20px]"}),
            json!({"class":"-mx-[20px] h-10"}),
            json!({"class":"mt-auto h-8"}),
        ];
        let mut boxes = [bounds(360., 200.), bounds(50., 40.), bounds(80., 32.)];
        FlexTree::new(&specs).unwrap().solve(&mut boxes).unwrap();
        assert_eq!((boxes[1].x, boxes[1].width), (-20., 400.));
        assert_eq!((boxes[2].x, boxes[2].y), (0., 168.));
    }

    #[test]
    fn percentage_keypad_reflows_with_native_intrinsics() {
        let specs = [
            json!({"class":"flex-row flex-wrap"}),
            json!({"width":"25%","height":"50%"}),
            json!({"class":"flex-1 min-w-0"}),
        ];
        let mut tree = FlexTree::new(&specs).unwrap();
        for width in [320., 640., 320.] {
            let mut boxes = [bounds(width, 200.), bounds(28., 24.), bounds(38., 20.)];
            tree.solve(&mut boxes).unwrap();
            assert_eq!(boxes[1].width, width / 4.);
            assert_eq!(boxes[1].height, 100.);
            assert_eq!(boxes[2].x, width / 4.);
            assert_eq!(boxes[2].width, width * 0.75);
        }
    }

    #[test]
    fn retained_layout_tracks_intrinsics_and_unconstrained_proposals() {
        let specs = [json!({"class":"flex-row"}), json!({}), json!({})];
        let mut retained = FlexTree::new(&specs).unwrap();
        for (width, label, height) in [
            (-1., 90., 20.),
            (310., 90., 20.),
            (310., 45., 40.),
            (310., 125., 15.),
            (-1., 45., 40.),
        ] {
            let input = || [bounds(width, -1.), bounds(label, height), bounds(60., 17.)];
            let mut actual = input();
            let mut expected = input();
            retained.solve(&mut actual).unwrap();
            FlexTree::new(&specs).unwrap().solve(&mut expected).unwrap();
            for (a, b) in actual.iter().zip(&expected) {
                assert_eq!((a.x, a.y, a.width, a.height), (b.x, b.y, b.width, b.height));
            }
        }
    }

    #[test]
    fn overlay_uses_parent_edges() {
        let specs = [
            json!({}),
            json!({"class":"absolute","left":"15","top":"20","bottom":"40","right":"10"}),
        ];
        let mut boxes = [bounds(400., 300.), bounds(2., 2.)];
        FlexTree::new(&specs).unwrap().solve(&mut boxes).unwrap();
        let b = &boxes[1];
        assert_eq!((b.x, b.y, b.width, b.height), (15., 20., 375., 240.));
    }
}
