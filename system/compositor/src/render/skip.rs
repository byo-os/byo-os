//! Leaves out frames that would look like the one before.
//!
//! Every message and every movement of the mouse makes the app update, which would draw
//! everything again. So the world only goes to the renderer if something in it has changed
//! that can be seen. If we should be wrong about that, it is corrected a moment later.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use bevy::app::{Inherited, Propagate};
use bevy::camera::primitives::{CascadesFrusta, Frustum};
use bevy::camera::visibility::{
    CascadesVisibleEntities, CubemapVisibleEntities, VisibleEntities, VisibleMeshEntities,
};
use bevy::core_pipeline::prepass::PreviousViewData;
use bevy::ecs::archetype::Archetype;
use bevy::ecs::change_detection::Tick;
use bevy::ecs::component::ComponentId;
use bevy::ecs::resource::IsResource;
use bevy::light::Cascades;
use bevy::light::cluster::Clusters;
use bevy::picking::hover::PickingInteraction;
use bevy::picking::pointer::{PointerInteraction, PointerLocation};
use bevy::platform::collections::HashSet;
use bevy::prelude::*;
use bevy::render::pipelined_rendering::RenderExtractApp;
use bevy::time::TimeReceiver;
use bevy::transform::components::TransformTreeChanged;
use bevy::ui::{ComputedUiRenderTargetInfo, ComputedUiTargetCamera};
use bevy::window::{CursorIcon, WindowOccluded};
use bevy::winit::{EventLoopProxyWrapper, WinitUserEvent};

use crate::buffer::Conversions;
use crate::frame::FrameRequests;
use crate::render::group::GroupMaterial;

/// For how long something may be missing from the screen at most.
const CORRECTED_AFTER: Duration = Duration::from_millis(250);

/// Something in the render world has to be drawn again.
#[derive(Resource, Clone, Default)]
pub struct NeedsFrame(Arc<AtomicBool>);

impl NeedsFrame {
    pub fn set(&self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

pub struct SkipPlugin;

impl Plugin for SkipPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<NeedsFrame>();
    }

    fn finish(&self, app: &mut App) {
        // The time would come from the renderer, which doesn't always run.
        app.world_mut().remove_resource::<TimeReceiver>();
        let Some(render_app) = app.get_sub_app_mut(RenderExtractApp) else {
            return;
        };
        let Some(mut extract) = render_app.take_extract() else {
            return;
        };
        let mut last = Last::default();
        render_app.set_extract(move |world, render_world| {
            if last.needs_frame(world) {
                extract(world, render_world);
            }
        });
    }
}

/// The last frame that was drawn.
#[derive(Default)]
struct Last {
    tick: Option<Tick>,
    /// What the window was like. The rest of its component changes with the mouse.
    window: Option<(UVec2, f32)>,
    /// When something was left out since then for the first time.
    skipped: Option<Instant>,
    /// Components that can't be seen.
    ignored: HashSet<ComponentId>,
}

impl Last {
    fn needs_frame(&mut self, world: &mut World) -> bool {
        let now = Instant::now();
        let is_late = (self.skipped).is_some_and(|since| now - since >= CORRECTED_AFTER);
        // Both have to be asked, as they remember what they have said.
        let is_asked_for = is_asked_for(world);
        let has_other_window = self.has_other_window(world);
        if is_late || is_asked_for || has_other_window || self.has_changed(world) {
            self.tick = Some(world.change_tick());
            self.skipped = None;
            return true;
        }
        if self.skipped.is_none() {
            self.skipped = Some(now);
            wake_later(world);
        }
        false
    }

    fn has_other_window(&mut self, world: &mut World) -> bool {
        let mut windows = world.query::<&Window>();
        let window = windows.iter(world).next();
        let window = window.map(|w| (w.physical_size(), w.scale_factor()));
        let is_other = self.window != window;
        self.window = window;
        is_other
    }

    fn has_changed(&mut self, world: &mut World) -> bool {
        let Some(last) = self.tick else {
            return true;
        };
        let this = world.change_tick();
        // Bevy writes these every time.
        self.ignore::<PreviousViewData>(world);
        self.ignore::<Inherited<ComputedUiRenderTargetInfo>>(world);
        self.ignore::<Inherited<ComputedUiTargetCamera>>(world);
        self.ignore::<Propagate<ComputedUiRenderTargetInfo>>(world);
        self.ignore::<Propagate<ComputedUiTargetCamera>>(world);
        self.ignore::<Cascades>(world);
        self.ignore::<CascadesFrusta>(world);
        self.ignore::<CascadesVisibleEntities>(world);
        self.ignore::<Clusters>(world);
        self.ignore::<CubemapVisibleEntities>(world);
        self.ignore::<Frustum>(world);
        self.ignore::<VisibleEntities>(world);
        self.ignore::<VisibleMeshEntities>(world);
        self.ignore::<TransformTreeChanged>(world);
        // These come from the mouse, and what they do to the screen shows elsewhere.
        self.ignore::<PickingInteraction>(world);
        self.ignore::<PointerInteraction>(world);
        self.ignore::<PointerLocation>(world);
        self.ignore::<CursorIcon>(world);
        let mut removed = world.removed_components().iter();
        let has_removed = removed.any(|(id, messages)| {
            // Resources are taken out of the world for a while when they are used.
            let is_resource = world.resource_entities().get(*id).is_some();
            let mut messages = messages.iter_current_update_messages();
            !is_resource && !self.ignored.contains(id) && messages.next().is_some()
        });
        if has_removed {
            return true;
        }
        let skipped = [
            world.component_id::<IsResource>(),
            world.component_id::<Window>(),
        ];
        let is_skipped = |archetype: &Archetype| {
            let mut skipped = skipped.iter().flatten();
            archetype.is_empty() || skipped.any(|id| archetype.contains(*id))
        };
        let tables = &world.storages().tables;
        let mut archetypes = world.archetypes().iter().filter(|a| !is_skipped(a));
        archetypes.any(|archetype| {
            let Some(table) = tables.get(archetype.table_id()) else {
                return false;
            };
            let mut components = archetype.table_components();
            components.any(|id| {
                if self.ignored.contains(&id) {
                    return false;
                }
                let ticks = table.get_changed_ticks_slice_for(id).unwrap_or_default();
                // SAFETY: Nothing else uses the world.
                let mut ticks = ticks.iter().map(|tick| unsafe { *tick.get() });
                ticks.any(|tick| tick.is_newer_than(last, this))
            })
        })
    }

    fn ignore<C: Component>(&mut self, world: &World) {
        self.ignored.extend(world.component_id::<C>());
    }
}

fn is_asked_for(world: &World) -> bool {
    let needs_frame = &world.resource::<NeedsFrame>().0;
    needs_frame.swap(false, Ordering::Relaxed)
        || world.resource::<Conversions>().is_waiting()
        || !world.resource::<FrameRequests>().visible.is_empty()
        || has_messages::<WindowOccluded>(world)
        || has_messages::<AssetEvent<Image>>(world)
        || has_messages::<AssetEvent<Mesh>>(world)
        || has_messages::<AssetEvent<Shader>>(world)
        || has_messages::<AssetEvent<StandardMaterial>>(world)
        || has_messages::<AssetEvent<GroupMaterial>>(world)
        || has_messages::<AssetEvent<TextureAtlasLayout>>(world)
}

fn has_messages<M: Message>(world: &World) -> bool {
    let messages = world.get_resource::<Messages<M>>();
    messages.is_some_and(|m| m.iter_current_update_messages().next().is_some())
}

/// Update once more in a moment, even if nothing happens.
fn wake_later(world: &World) {
    let Some(proxy) = world.get_resource::<EventLoopProxyWrapper>() else {
        return;
    };
    let proxy = (**proxy).clone();
    let wake = move || {
        std::thread::sleep(CORRECTED_AFTER);
        let _ = proxy.send_event(WinitUserEvent::WakeUp);
    };
    let thread = std::thread::Builder::new().name("late-frame".into());
    if let Err(e) = thread.spawn(wake) {
        warn!("can't start a thread: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn world() -> (World, Last) {
        let mut world = World::new();
        world.init_resource::<NeedsFrame>();
        world.init_resource::<Conversions>();
        world.init_resource::<FrameRequests>();
        let mut last = Last::default();
        assert!(last.needs_frame(&mut world), "the first one");
        world.clear_trackers();
        assert!(!last.needs_frame(&mut world), "nothing has changed");
        world.clear_trackers();
        (world, last)
    }

    #[test]
    fn what_can_be_seen_is_drawn() {
        let (mut world, mut last) = world();
        let mut check = |world: &mut World, what: &str| {
            assert!(last.needs_frame(world), "{what}");
            world.clear_trackers();
            assert!(!last.needs_frame(world), "{what} is done");
            world.clear_trackers();
        };
        let node = world.spawn(Node::default()).id();
        check(&mut world, "new");
        world.get_mut::<Node>(node).unwrap().width = Val::Px(1.0);
        check(&mut world, "changed");
        world.entity_mut(node).remove::<Node>();
        check(&mut world, "removed");
        world.despawn(node);
        world.resource::<NeedsFrame>().set();
        check(&mut world, "asked for");
        world.resource_mut::<FrameRequests>().visible.push(1);
        assert!(last.needs_frame(&mut world));
    }

    #[test]
    fn mouse_movements_are_not_drawn() {
        let (mut world, mut last) = world();
        let window = world.spawn(Window::default()).id();
        assert!(last.needs_frame(&mut world));
        world.clear_trackers();
        let mut component = world.get_mut::<Window>(window).unwrap();
        component.set_physical_cursor_position(Some((3.0, 4.0).into()));
        world.spawn(PointerInteraction::default());
        assert!(!last.needs_frame(&mut world));

        let mut component = world.get_mut::<Window>(window).unwrap();
        component.resolution.set(300.0, 200.0);
        assert!(last.needs_frame(&mut world));
    }

    #[test]
    fn what_was_missed_is_corrected() {
        let (mut world, mut last) = world();
        std::thread::sleep(CORRECTED_AFTER);
        assert!(last.needs_frame(&mut world));
        assert!(!last.needs_frame(&mut world));
    }
}
