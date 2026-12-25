//! Measure request handling — responds to `?measure` with computed dimensions.
//!
//! Requests are buffered in PreUpdate (by `process_commands`) and processed
//! in PostUpdate after layout, so responses contain current-frame dimensions.

use bevy::prelude::*;
use bevy::text::ComputedTextBlock;
use bevy::ui::{UiGlobalTransform, UiSystems};
use bevy::window::PrimaryWindow;
use parley::Cursor;

use crate::components::ByoWindow;
use crate::id_map::IdMap;
use crate::io::StdoutEmitter;
use crate::render::layer::LayerRender;
use crate::resize::compute_dimensions;
use crate::tree::ByoNode;

pub struct MeasurePlugin;

impl Plugin for MeasurePlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<MeasureRequest>()
            .add_message::<TextHitRequest>()
            .add_systems(
                PostUpdate,
                (respond_to_measures, respond_to_text_hits).after(UiSystems::PostLayout),
            );
    }
}

/// A buffered `?measure` request awaiting layout completion.
#[derive(Message)]
pub struct MeasureRequest {
    pub target: String,
    pub seq: u64,
}

/// PostUpdate system: responds to buffered `?measure` requests with
/// computed dimensions from the current frame's layout pass.
#[allow(clippy::too_many_arguments)]
fn respond_to_measures(
    mut requests: MessageReader<MeasureRequest>,
    id_map: Res<IdMap>,
    computed_nodes: Query<&ComputedNode>,
    transforms: Query<&UiGlobalTransform>,
    layers: Query<&LayerRender>,
    windows: Query<&Window, With<PrimaryWindow>>,
    parts: Query<&ByoWindow>,
    emitter: Res<StdoutEmitter>,
) {
    for req in requests.read() {
        // Whoever asks waits for an answer, even if there is nothing to say.
        let size = id_map.get_entity(&req.target).and_then(|entity| {
            if let Ok(layer) = layers.get(entity) {
                // The size of its content is that of its UI root.
                let (w, h) = (layer.width as f64, layer.height as f64);
                let content = computed_nodes.get(layer.ui_root).map(compute_dimensions);
                let (_, _, cw, ch) = content.unwrap_or((w, h, w, h));
                Some((w, h, cw, ch))
            } else if parts.contains(entity) {
                // Windows only position their layers in the one on the screen.
                let window = windows.iter().next()?;
                let (w, h) = (window.width() as f64, window.height() as f64);
                Some((w, h, w, h))
            } else {
                computed_nodes.get(entity).ok().map(compute_dimensions)
            }
        });
        let seq = req.seq;
        let Some((w, h, cw, ch)) = size else {
            emitter.frame(|em| byo::byo_write!(em, .measure {seq} error="not-found"));
            continue;
        };
        let [w, h, cw, ch] = [w, h, cw, ch].map(|v| format!("{v:.1}"));
        // Where it is in the window, if it is part of the layout there.
        let entity = id_map.get_entity(&req.target);
        let origin = entity.and_then(|e| {
            let node = computed_nodes.get(e).ok()?;
            let corner = transforms.get(e).ok()?.transform_point2(node.size() / -2.0);
            Some((corner * node.inverse_scale_factor).to_array())
        });
        let origin = origin.map(|p| p.map(|v| format!("{v:.1}")));
        emitter.frame(|em| {
            byo::byo_write!(em,
                .measure {seq} width={w} height={h} content-width={cw} content-height={ch}
                    if let Some([x, y]) = &origin { x={x.as_str()} y={y.as_str()} }
            )
        });
    }
}

/// A buffered `?text-hit` request: where in the text of an object is this point?
#[derive(Message)]
pub struct TextHitRequest {
    pub target: String,
    pub seq: u64,
    /// In logical pixels, relative to the window, like `client-x` in events.
    pub point: Vec2,
}

/// Answer with the text in the target that is closest to the point, and the number
/// of characters before it. Clicks next to a line or behind its end count, too.
fn respond_to_text_hits(
    mut requests: MessageReader<TextHitRequest>,
    id_map: Res<IdMap>,
    objects: Query<&ByoNode>,
    texts: Query<(&Text, &ComputedTextBlock, &ComputedNode, &UiGlobalTransform)>,
    emitter: Res<StdoutEmitter>,
) {
    for request in requests.read() {
        let mut closest: Option<(f32, &str, usize)> = None;
        let mut stack: Vec<Entity> = id_map.get_entity(&request.target).into_iter().collect();
        while let Some(entity) = stack.pop() {
            let Ok(object) = objects.get(entity) else {
                continue;
            };
            stack.extend(&object.children);
            let Ok((text, block, node, transform)) = texts.get(entity) else {
                continue;
            };
            let Some(id) = object.id.as_deref() else {
                continue;
            };
            let point = request.point / node.inverse_scale_factor;
            let point = transform.inverse().transform_point2(point);
            let half = node.size() / 2.0;
            let distance = (point.abs() - half).max(Vec2::ZERO);
            // Lines matter more than how far away it is in one.
            let distance = distance.y * 1e4 + distance.x;
            if closest.is_some_and(|(d, ..)| d <= distance) {
                continue;
            }
            let point = point + half - node.content_inset().min_inset;
            let cursor = Cursor::from_point(block.buffer(), point.x, point.y);
            let before = text.get(..cursor.index()).unwrap_or(text);
            closest = Some((distance, id, before.chars().count()));
        }
        let seq = request.seq;
        emitter.frame(|em| match closest {
            Some((_, id, index)) => {
                byo::byo_write!(em, .text-hit {seq} target={id} index={index.to_string()})
            }
            None => byo::byo_write!(em, .text-hit {seq} error="not-found"),
        });
    }
}
