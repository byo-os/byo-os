//! Measure request handling — responds to `?measure` with computed dimensions.
//!
//! Requests are buffered in PreUpdate (by `process_commands`) and processed
//! in PostUpdate after layout, so responses contain current-frame dimensions.

use bevy::prelude::*;
use bevy::ui::UiSystems;
use bevy::window::PrimaryWindow;

use crate::components::ByoWindow;
use crate::id_map::IdMap;
use crate::io::StdoutEmitter;
use crate::render::layer::LayerRender;
use crate::resize::compute_dimensions;

pub struct MeasurePlugin;

impl Plugin for MeasurePlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<MeasureRequest>()
            .add_systems(PostUpdate, respond_to_measures.after(UiSystems::Layout));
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
fn respond_to_measures(
    mut requests: MessageReader<MeasureRequest>,
    id_map: Res<IdMap>,
    computed_nodes: Query<&ComputedNode>,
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
        emitter.frame(|em| {
            byo::byo_write!(em,
                .measure {seq} width={w} height={h} content-width={cw} content-height={ch}
            )
        });
    }
}
