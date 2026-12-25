//! BYO compositor plugin — registers resources, events, and systems.

use bevy::prelude::*;
use bevy::render::render_resource::PipelineCache;
use bevy::render::{Render, RenderApp, RenderSystems};
use bevy::ui::UiSystems;
use bevy::window::RequestRedraw;
use bevy::winit::{EventLoopProxy, EventLoopProxyWrapper, WinitUserEvent};

use crate::commands;
use crate::events;
use crate::font;
use crate::id_map::IdMap;
use crate::io::{self, ByoBatch};
use crate::kitty_gfx;
use crate::measure;
use crate::resize;
use crate::scroll;
use crate::scroll_message;
use crate::style;
use crate::transition;
use crate::tty;

/// Conversion factor from protocol pixel coordinates to 3D world units (meters).
/// Computed from the assumed logical PPI: `world_scale = 1.0 / (ppi * 39.3701)`.
#[derive(Resource)]
pub struct WorldScale(pub f32);

pub struct ByoPlugin;

impl Plugin for ByoPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<IdMap>()
            .init_resource::<events::observers::PointerEnterState>()
            .init_resource::<events::observers::FrameCaptures>()
            .add_systems(First, events::observers::update_frame_captures)
            .init_resource::<kitty_gfx::store::KittyGfxImageStore>()
            .init_resource::<io::DeferredTtyEvents>()
            .init_resource::<scroll::ScrollPhysics>()
            .init_resource::<resize::ResizeSeqCounter>()
            .add_message::<ByoBatch>()
            .add_systems(
                Startup,
                (
                    font::setup_font_store,
                    io::setup_io,
                    setup_engine,
                    tty::setup_root_tty,
                )
                    .chain(),
            )
            .add_systems(
                PreUpdate,
                io::process_stdin_events.before(commands::process_commands),
            )
            .add_plugins(measure::MeasurePlugin)
            .add_plugins(scroll_message::ScrollMessagePlugin)
            .add_systems(
                PostUpdate,
                resize::emit_resize_events.after(UiSystems::Layout),
            )
            .add_systems(
                Update,
                (
                    scroll::track_scroll_touch_phase,
                    events::observers::handle_cursor_left,
                    events::observers::handle_captured_pointer,
                ),
            );

        add_object_systems(app);
        redraw_until_ready(app);

        // Register global pointer event observers
        events::observers::register_observers(app);
    }
}

/// Keep drawing while shaders compile or fonts load.
///
/// Both happen in the background, and what needs them isn't drawn until they are
/// done. Without this, a UI that doesn't change stays invisible until the next
/// input event.
fn redraw_until_ready(app: &mut App) {
    app.add_systems(
        Update,
        |fonts: Res<font::FontStore>,
         assets: Res<AssetServer>,
         mut redraw: MessageWriter<RequestRedraw>| {
            if fonts.is_loading(&assets) {
                redraw.write(RequestRedraw);
            }
        },
    );

    let Some(proxy) = app.world().get_resource::<EventLoopProxyWrapper>() else {
        return;
    };
    let proxy: EventLoopProxy<WinitUserEvent> = (**proxy).clone();
    if let Some(render_app) = app.get_sub_app_mut(RenderApp) {
        render_app.add_systems(
            Render,
            (move |pipelines: Res<PipelineCache>| {
                if pipelines.waiting_pipelines().next().is_some() {
                    let _ = proxy.send_event(WinitUserEvent::WakeUp);
                }
            })
            .in_set(RenderSystems::Cleanup),
        );
    }
}

/// The systems that apply commands and turn props into what Bevy renders.
/// They don't need a display, so tests can run them.
pub fn add_object_systems(app: &mut App) {
    app.add_systems(
        PreUpdate,
        (commands::process_commands, io::process_deferred_tty).chain(),
    )
    .add_systems(
        PostUpdate,
        (
            (
                transition::systems::handle_view_transitions,
                transition::systems::handle_window_transitions,
                transition::systems::handle_layer_transitions,
                transition::systems::handle_tty_transitions,
            )
                .chain(),
            (
                style::reconcile_views,
                style::reconcile_view_images,
                style::reconcile_view_transforms,
                style::reconcile_text,
                style::reconcile_tty_style,
                style::reconcile_windows,
                style::reconcile_layers,
                style::reconcile_view_picking,
                style::reconcile_text_picking,
                style::reconcile_layer_picking,
                style::reconcile_window_picking,
                tty::resize_tty,
                tty::reconcile_tty,
                kitty_gfx::placement::reconcile_tty_placements,
                ApplyDeferred,
                style::apply_overscroll_offset,
                style::limit_node_sizes,
            )
                .chain(),
        )
            .chain()
            .before(UiSystems::Prepare),
    )
    .add_systems(
        Update,
        (
            transition::systems::tick_view_transitions,
            transition::systems::tick_window_transitions,
            transition::systems::tick_layer_transitions,
            transition::systems::tick_tty_transitions,
            scroll::tick_scroll_physics,
        ),
    );
}

/// Startup system: spawn the propagation engine thread.
fn setup_engine(mut commands: Commands, emitter: Res<io::StdoutEmitter>) {
    let capture_state = events::engine::CaptureState::default();
    let handle = events::engine::spawn_engine(emitter.clone(), capture_state.clone());
    commands.insert_resource(capture_state);
    commands.insert_resource(handle);
}
