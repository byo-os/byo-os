//! Measure request handling — responds to `?measure` with computed dimensions.
//!
//! Requests are buffered in PreUpdate (by `process_commands`) and processed
//! in PostUpdate after layout, so responses contain current-frame dimensions.

mod fit;

pub use fit::FitWatch;

use bevy::prelude::*;
use bevy::text::ComputedTextBlock;
use bevy::ui::{CalculatedClip, UiGlobalTransform, UiSystems};

use crate::components::ByoWindow;
use crate::id_map::IdMap;
use crate::io::StdoutEmitter;
use crate::props::text::TextProps;
use crate::render::group::{aabb, clipped};
use crate::render::layer::LayerRender;
use crate::resize::compute_dimensions;
use crate::screens::Screens;
use crate::text::caret_in_window;
use crate::tree::ByoNode;

pub struct MeasurePlugin;

impl Plugin for MeasurePlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<MeasureRequest>().add_systems(
            PostUpdate,
            (
                respond_to_measures,
                fit::respond,
                fit::watch.run_if(any_with_component::<FitWatch>),
            )
                .chain()
                .after(UiSystems::PostLayout),
        );
    }
}

/// A buffered `?measure` request awaiting layout completion.
#[derive(Message)]
pub struct MeasureRequest {
    pub target: String,
    pub seq: u64,
    /// Not about all of a text, but the caret before this character
    pub index: Option<usize>,
    /// The caret is at the character before it, where the text changes its direction.
    pub is_upstream: bool,
    /// Not how large it is, but how large it would have to be to show all that is in it
    pub is_fit: bool,
}

/// PostUpdate system: responds to buffered `?measure` requests with
/// computed dimensions from the current frame's layout pass.
#[allow(clippy::too_many_arguments)]
fn respond_to_measures(
    mut requests: MessageReader<MeasureRequest>,
    id_map: Res<IdMap>,
    computed_nodes: Query<&ComputedNode>,
    transforms: Query<(
        &UiGlobalTransform,
        Option<&CalculatedClip>,
        Option<&InheritedVisibility>,
    )>,
    layers: Query<&LayerRender>,
    screens: Res<Screens>,
    parts: Query<&ByoNode, With<ByoWindow>>,
    texts: Query<(
        &TextProps,
        &ComputedTextBlock,
        &ComputedNode,
        &UiGlobalTransform,
    )>,
    emitter: Res<StdoutEmitter>,
) {
    for req in requests.read().filter(|r| !r.is_fit) {
        if let Some(index) = req.index {
            let text = id_map
                .get_entity(&req.target)
                .and_then(|e| texts.get(e).ok());
            let caret = text.map(|(props, block, node, transform)| {
                let content = props.content.as_deref().unwrap_or_default();
                let rect =
                    caret_in_window(content, block, node, transform, (index, req.is_upstream));
                let scale = node.inverse_scale_factor;
                [rect.width(), rect.height(), rect.min.x, rect.min.y]
                    .map(|v| format!("{:.1}", v * scale))
            });
            let seq = req.seq;
            emitter.frame(|em| match &caret {
                Some([w, h, x, y]) => byo::byo_write!(em,
                    .measure {seq} width={w.as_str()} height={h.as_str()} x={x.as_str()} y={y.as_str()}
                ),
                None => byo::byo_write!(em, .measure {seq} error="not-found"),
            });
            continue;
        }
        // Whoever asks waits for an answer, even if there is nothing to say.
        let size = id_map.get_entity(&req.target).and_then(|entity| {
            if let Ok(layer) = layers.get(entity) {
                // The size of its content is that of its UI root.
                let (w, h) = (layer.width as f64, layer.height as f64);
                let content = computed_nodes.get(layer.ui_root).map(compute_dimensions);
                let (_, _, cw, ch) = content.unwrap_or((w, h, w, h));
                Some((w, h, cw, ch))
            } else if let Ok(node) = parts.get(entity) {
                // Windows only position their layers on the screen.
                let screen = screens.of(Some(node))?;
                let (w, h) = (screen.place.width, screen.rest().height);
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
        let place = entity.and_then(|e| {
            let node = computed_nodes.get(e).ok()?;
            Some((node, transforms.get(e).ok()?))
        });
        let origin = place.map(|(node, (transform, ..))| {
            let corner = transform.transform_point2(node.size() / -2.0);
            (corner * node.inverse_scale_factor).to_array()
        });
        // Nothing of it can be seen, such as if it was scrolled away.
        let is_hidden = place.is_some_and(|(node, (transform, clip, visibility))| {
            clipped(aabb(transform, node.size() / 2.0), clip).is_empty()
                || visibility.is_some_and(|v| !v.get())
        });
        let origin = origin.map(|p| p.map(|v| format!("{v:.1}")));
        emitter.frame(|em| {
            byo::byo_write!(em,
                .measure {seq} width={w} height={h} content-width={cw} content-height={ch}
                    if let Some([x, y]) = &origin { x={x.as_str()} y={y.as_str()} }
                    if is_hidden { hidden }
            )
        });
    }
}
