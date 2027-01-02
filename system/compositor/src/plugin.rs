//! BYO compositor plugin — registers resources, events, and systems.

use bevy::asset::AssetEventSystems;
use bevy::camera::CameraUpdateSystems;
use bevy::camera::visibility::VisibilitySystems;
use bevy::picking::{PickingSystems, events::pointer_events, hover::generate_hovermap};
use bevy::prelude::*;
use bevy::ui::UiSystems;
use bevy::window::RequestRedraw;
#[cfg(feature = "gpu")]
use bevy::{
    render::render_resource::PipelineCache,
    render::{Render, RenderApp, RenderSystems},
};

use crate::commands;
use crate::events;
use crate::font;
use crate::id_map::IdMap;
use crate::io::{self, ByoBatch};
use crate::kitty_gfx;
use crate::measure;
use crate::render::edges;
use crate::render::group;
use crate::render::matter;
use crate::render::mirror;
use crate::render::relief;
#[cfg(feature = "gpu")]
use crate::render::skip::NeedsFrame;
use crate::render::splash;
use crate::resize;
use crate::scale;
use crate::screens;
use crate::scroll;
use crate::scroll_message;
use crate::style;
use crate::terminal;
use crate::transition;
use crate::tree;
use crate::tty;
use crate::wake::Waker;

/// Conversion factor from protocol pixel coordinates to 3D world units (meters).
/// Computed from the assumed logical PPI: `world_scale = 1.0 / (ppi * 39.3701)`.
#[derive(Resource)]
pub struct WorldScale(pub f32);

/// What commands and props become, before anything is laid out
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ObjectsSet;

pub struct ByoPlugin;

impl Plugin for ByoPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<IdMap>()
            .init_resource::<kitty_gfx::store::KittyGfxImageStore>()
            .init_resource::<io::DeferredTtyEvents>()
            .init_resource::<io::Received>()
            .init_resource::<scroll::ScrollPhysics>()
            .init_resource::<resize::ResizeSeqCounter>()
            .add_message::<ByoBatch>()
            .add_systems(
                Startup,
                (
                    font::setup_font_store,
                    |mut commands: Commands| commands.insert_resource(io::StdoutEmitter::new()),
                    setup_engine,
                    io::setup_io,
                    tty::setup_root_tty,
                )
                    .chain(),
            )
            .add_systems(
                PreUpdate,
                io::process_stdin_events.before(commands::process_commands),
            )
            .add_plugins((
                measure::MeasurePlugin,
                crate::text::MarksPlugin,
                terminal::TerminalPlugin,
            ))
            .add_plugins(crate::frame::FramePlugin)
            .add_plugins(crate::idle::IdlePlugin)
            .add_plugins(crate::render::keep::KeepPlugin)
            .add_plugins(crate::render::skip::SkipPlugin)
            .add_plugins(crate::render::cover::CoverPlugin)
            .add_plugins(crate::screenshot::ScreenshotPlugin)
            .add_plugins(scroll_message::ScrollMessagePlugin)
            .add_systems(
                PostUpdate,
                resize::emit_resize_events.after(UiSystems::Layout),
            )
            .add_systems(First, io::Pings::start_update)
            .add_systems(Last, io::Pings::end_update)
            // What is scrolled hears of it in the same frame.
            .add_systems(
                PreUpdate,
                scroll::track_scroll_touch_phase.before(PickingSystems::Hover),
            );

        #[cfg(feature = "gpu")]
        app.add_plugins((
            crate::render::backdrop::GroupPlugin,
            crate::render::rings::RingsPlugin,
            crate::render::stack::StackPlugin,
            crate::hdr::SurfacePlugin,
            crate::buffer::render::BufferPlugin,
        ));
        // What these would do besides drawing
        #[cfg(not(feature = "gpu"))]
        crate::render::init_materials(app.init_resource::<crate::buffer::Conversions>());

        add_object_systems(app);
        redraw_until_ready(app);

        add_pointer_events(app);
        events::gesture::build_touchpads(app);
        add_seats(app);
    }
}

/// Keep drawing while shaders compile or fonts load.
///
/// Both happen in the background, and what needs them isn't drawn until they are
/// done. Without this, a UI that doesn't change stays invisible until the next
/// input event.
pub fn redraw_until_ready(app: &mut App) {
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
    #[cfg(feature = "gpu")]
    redraw_until_compiled(app);
}

/// Shaders are compiled in the background, and what needs them comes one frame later.
#[cfg(feature = "gpu")]
fn redraw_until_compiled(app: &mut App) {
    let Some(waker) = app.world().get_resource::<Waker>() else {
        return;
    };
    let waker = waker.clone();
    let needs = app.world_mut().get_resource_or_init::<NeedsFrame>().clone();
    if let Some(render_app) = app.get_sub_app_mut(RenderApp) {
        render_app.add_systems(
            Render,
            (move |pipelines: Res<PipelineCache>, mut was_waiting: Local<bool>| {
                // The last ones are only used in the next frame.
                let is_waiting = pipelines.waiting_pipelines().next().is_some();
                if std::mem::replace(&mut *was_waiting, is_waiting) || is_waiting {
                    needs.set();
                    waker.wake();
                }
            })
            .in_set(RenderSystems::Cleanup),
        );
    }
}

/// The systems that apply commands and turn props into what Bevy renders.
/// They don't need a display, so tests can run them.
pub fn add_object_systems(app: &mut App) {
    app.init_resource::<style::breakpoint::Breakpoints>()
        .init_resource::<scale::Scale>();
    screens::build(app);
    crate::native::build(app);
    crate::access::build(app);
    app.add_systems(
        PostUpdate,
        (scale::tell_display, scale::fit_camera)
            .after(screens::arrange)
            .after(screens::fit_plane)
            .after(CameraUpdateSystems)
            .before(UiSystems::Prepare),
    )
    .add_systems(
        PreUpdate,
        (commands::process_commands, io::process_deferred_tty).chain(),
    )
    .add_systems(
        PostUpdate,
        (
            (
                font::update_fonts,
                crate::software::live::choose,
                screens::arrange,
                style::theme::update_theme,
                style::theme::draw_letters,
                style::theme::tell_theme,
                style::breakpoint::inherit,
                style::safe::inherit_safe_areas,
                style::ink::inherit,
                style::reconcile_views,
                tree::remove_left,
            )
                .chain(),
            (mirror::find, style::reconcile_view_images).chain(),
            style::reconcile_text,
            tty::update_tty_fonts,
            style::reconcile_tty_style,
            style::reconcile_windows,
            style::reconcile_layers,
            style::reconcile_picking,
            ApplyDeferred,
            style::inherit_pointer_events,
            tty::resize_tty,
            (terminal::tell_owners, tty::reconcile_tty).chain(),
            kitty_gfx::placement::reconcile_tty_placements,
            ApplyDeferred,
            (style::apply_overscroll_offset, scroll::draw_glows).chain(),
            style::free_root_nodes,
            (style::limit_node_sizes, style::mark_from_right),
            (group::inherit_matte, group::update_groups).chain(),
            ApplyDeferred,
            transition::systems::redraw_transitions,
        )
            .chain()
            .in_set(ObjectsSet)
            .before(UiSystems::Prepare)
            // What is hidden isn't seen for a frame first.
            .before(VisibilitySystems::VisibilityPropagate),
    )
    .add_systems(
        PostUpdate,
        group::update_outlines
            .after(UiSystems::Prepare)
            .before(UiSystems::Layout),
    )
    .add_systems(
        PostUpdate,
        (style::breakpoint::measure, style::tilt_texts).after(UiSystems::PostLayout),
    )
    .add_systems(
        PostUpdate,
        style::concentric::round_corners
            .after(UiSystems::Layout)
            .before(UiSystems::PostLayout),
    )
    .add_systems(
        PostUpdate,
        group::arrange_groups
            .after(UiSystems::PostLayout)
            .after(UiSystems::Stack)
            .after(VisibilitySystems::VisibilityPropagate)
            .before(AssetEventSystems),
    )
    .add_systems(
        PostUpdate,
        mirror::arrange
            .after(group::arrange_groups)
            .before(AssetEventSystems),
    );
    #[cfg(feature = "gpu")]
    app.add_systems(PostUpdate, group::mark_reduced.after(group::arrange_groups));
    app.add_systems(
        PostUpdate,
        edges::draw_edges
            .after(UiSystems::PostLayout)
            .before(AssetEventSystems),
    )
    .add_systems(
        PostUpdate,
        matter::draw_matters
            .after(UiSystems::PostLayout)
            .before(AssetEventSystems),
    )
    .add_systems(
        PostUpdate,
        relief::draw_reliefs
            .after(UiSystems::PostLayout)
            .after(style::concentric::round_corners)
            .before(AssetEventSystems),
    )
    .add_message::<splash::Press>()
    .add_systems(
        PostUpdate,
        splash::draw_splashes
            .after(UiSystems::PostLayout)
            .before(AssetEventSystems),
    )
    .add_systems(
        PreUpdate,
        group::pick_by_window.before(PickingSystems::Backend),
    )
    .init_resource::<group::Picked>()
    .add_systems(
        Update,
        (
            transition::systems::tick_node_transitions,
            transition::systems::tick_window_transitions,
            transition::systems::tick_layer_transitions,
            (scroll::update_overscroll, scroll::tick_scroll_physics).chain(),
        ),
    );
}

/// The systems and observers that turn what pointers do into events.
pub fn add_pointer_events(app: &mut App) {
    use events::observers;
    app.insert_resource(crate::cursor::Shown("default"))
        .init_resource::<observers::PointerEnterState>()
        .init_resource::<observers::FrameCaptures>()
        .init_resource::<events::lock::PointerLock>()
        .init_resource::<events::drag::Drags>()
        .init_resource::<screens::guests::GuestInput>()
        .add_systems(
            First,
            (
                observers::update_frame_captures,
                screens::guests::update.after(PickingSystems::Input),
            )
                .chain(),
        )
        .add_systems(
            PreUpdate,
            (
                observers::limit_guests,
                events::drag::update_drags,
                events::drag::place_held,
                observers::apply_pointer_captures,
                events::lock::update_lock,
                events::lock::send_movement,
            )
                .chain()
                .after(generate_hovermap)
                .before(pointer_events),
        )
        .add_systems(
            Update,
            (
                observers::handle_cursor_left,
                observers::release_stale_captures,
                observers::send_side_buttons,
            ),
        );
    observers::register_observers(app);
    events::gesture::build(app);
    events::touch::build(app);
    app.add_systems(PostUpdate, crate::cursor::update_cursor);
}

/// Focus and keys. This comes last, so that the focus can go to something that is
/// new, and see its props and layout.
pub fn add_seats(app: &mut App) {
    app.add_message::<events::seat::SeatInput>().add_systems(
        PostUpdate,
        events::seat::run_seats
            .after(style::reconcile_picking)
            .after(UiSystems::PostLayout)
            .after(VisibilitySystems::VisibilityPropagate),
    );
    app.init_resource::<events::dead_keys::KeyboardLayout>();
    #[cfg(target_os = "macos")]
    app.add_systems(PreUpdate, events::layout_mac::read_layout);
}

/// Startup system: spawn the propagation engine thread.
pub fn setup_engine(mut commands: Commands, emitter: Res<io::StdoutEmitter>, waker: Res<Waker>) {
    let capture_state = events::engine::CaptureState::default();
    let (tx, rx) = std::sync::mpsc::channel();
    let waker = (*waker).clone();
    let on_key_done = move |done| {
        if tx.send(done).is_ok() {
            waker.wake();
        }
    };
    let handle = events::engine::spawn_engine(emitter.clone(), capture_state.clone(), on_key_done);
    let client = events::seat::client_name();
    commands.insert_resource(events::seat::Seats::new(client, rx));
    commands.insert_resource(capture_state);
    commands.insert_resource(handle);
}
