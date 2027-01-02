//! Leaves out frames that would look like the one before.
//!
//! Every message and every movement of the mouse makes the app update, which would draw
//! everything again. So the world only goes to the renderer if something in it has changed
//! that can be seen. If we should be wrong about that, it is corrected a moment later.

use std::cell::UnsafeCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use bevy::app::{Inherited, Propagate};
use bevy::camera::primitives::{CascadesFrusta, Frustum};
use bevy::camera::visibility::{
    CascadesVisibleEntities, CubemapVisibleEntities, VisibleEntities, VisibleMeshEntities,
};
use bevy::ecs::archetype::Archetype;
use bevy::ecs::change_detection::Tick;
use bevy::ecs::component::ComponentId;
use bevy::ecs::observer::{ObservedBy, Observer};
use bevy::ecs::resource::IsResource;
use bevy::picking::hover::PickingInteraction;
use bevy::picking::pointer::{PointerInteraction, PointerLocation};
use bevy::platform::collections::HashSet;
use bevy::prelude::*;
use bevy::time::TimeReceiver;
use bevy::transform::components::TransformTreeChanged;
use bevy::ui::{ComputedUiRenderTargetInfo, ComputedUiTargetCamera};
use bevy::window::{CursorIcon, RequestRedraw, WindowOccluded};
#[cfg(feature = "gpu")]
use bevy::{
    core_pipeline::prepass::PreviousViewData, light::Cascades, light::cluster::Clusters,
    render::pipelined_rendering::RenderExtractApp,
};

use crate::buffer::Conversions;
use crate::frame::FrameRequests;
use crate::gpu::{Captured, Capturing, Screenshot, StandardMaterial};
use crate::render::edges::EdgesMaterial;
use crate::render::group::GroupMaterial;
use crate::render::keep::{Changes, Keeper};
use crate::render::matter::MatterMaterial;
use crate::render::relief::ReliefMaterial;
use crate::render::splash::SplashMaterial;
use crate::screens;
use crate::screenshot::{Parts, ScreenshotRequests};
#[cfg(feature = "gpu")]
use crate::software::{Software, gpu};
use crate::wake::Waker;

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

/// When frames were drawn, in microseconds of the monotonic clock.
#[derive(Resource, Default, Clone, Copy)]
pub struct Drawn {
    pub last: u64,
    /// The last one that may look different from the one before.
    pub new: u64,
}

pub struct SkipPlugin;

impl Plugin for SkipPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<NeedsFrame>()
            .init_resource::<Drawn>()
            .add_systems(First, forget_redraws);
    }

    fn finish(&self, app: &mut App) {
        // The time would come from the renderer, which doesn't always run.
        app.world_mut().remove_resource::<TimeReceiver>();
        #[cfg(feature = "gpu")]
        if let Some(render_app) = app.get_sub_app_mut(RenderExtractApp)
            && let Some(mut extract) = render_app.take_extract()
        {
            let mut last = Last::default();
            render_app.set_extract(move |world, render_world| {
                if world.contains_resource::<Software>() {
                    // Everything has to be drawn once the GPU does it again.
                    last = Last::default();
                    gpu::extract(world, |world| extract(world, render_world));
                } else if last.needs_frame(world) {
                    extract(world, render_world);
                }
            });
        }
    }
}

/// Bevy keeps these for several frames, and updates again for each time that it sees them.
/// That would be as often as it can, as an update that draws nothing doesn't wait either.
fn forget_redraws(mut redraws: ResMut<Messages<RequestRedraw>>) {
    // The event loop has seen them after the last update.
    redraws.clear();
}

/// The last frame that was drawn.
#[derive(Default)]
pub struct Last {
    tick: Option<Tick>,
    /// What the windows were like. The rest of their component changes with the mouse.
    windows: Vec<(Entity, UVec2, f32)>,
    /// When something was left out since then for the first time.
    skipped: Option<Instant>,
    /// The last frame was only drawn because of that.
    is_corrected: bool,
    /// Components that can't be seen.
    ignored: HashSet<ComponentId>,
    keeper: Keeper,
}

impl Last {
    pub fn needs_frame(&mut self, world: &mut World) -> bool {
        let now = Instant::now();
        let is_late = (self.skipped).is_some_and(|since| now - since >= CORRECTED_AFTER);
        // Both have to be asked, as they remember what they have said.
        let is_wanted = take_wish(world);
        let has_other_picture = has_other_picture(world);
        let has_other_window = self.has_other_window(world);
        let mut changes = self.changes(world);
        changes.is_all |= is_wanted || has_other_window;
        let is_new = has_other_picture || changes.is_all || !changes.entities.is_empty();
        // Whoever has a copy of a screen may need one now, even if nothing is new.
        let (is_copied, has_copy) = screens::is_due(world, is_new || is_late);
        let is_asked_for = is_asked_for(world);
        if is_new || is_late || is_copied || is_asked_for {
            changes.is_all |= is_asked_for || has_screenshots(world);
            changes.is_late = is_late;
            self.keeper.note(world, changes, self.tick);
            self.tick = Some(world.change_tick());
            self.skipped = None;
            self.is_corrected = is_late && !is_new;
            let now = crate::frame::now();
            world.resource_mut::<Drawn>().last = now;
            if is_new {
                world.resource_mut::<Drawn>().new = now;
                if has_screenshots(world) {
                    // They wait for something new, so this is the right frame.
                    let result = world.run_system_cached(crate::screenshot::take);
                    if let Err(e) = result {
                        warn!("can't take a screenshot: {e}");
                    }
                    wake(world);
                }
            }
            return true;
        }
        // A copy of the frame that has corrected everything is no reason for another one, or that would never end.
        if self.skipped.is_none() && !(self.is_corrected && has_copy) {
            self.skipped = Some(now);
            wake_later(world);
        }
        false
    }

    /// The last frame is only there in case that something was missed.
    pub fn is_corrected(&self) -> bool {
        self.is_corrected
    }

    fn has_other_window(&mut self, world: &mut World) -> bool {
        let mut windows = world.query::<(Entity, &Window)>();
        let windows = windows.iter(world);
        let windows = windows.map(|(e, w)| (e, w.physical_size(), w.scale_factor()));
        let mut windows: Vec<_> = windows.collect();
        windows.sort_by_key(|(entity, ..)| *entity);
        let is_other = self.windows != windows;
        self.windows = windows;
        is_other
    }

    fn changes(&mut self, world: &mut World) -> Changes {
        let mut changes = Changes::default();
        let Some(last) = self.tick else {
            changes.is_all = true;
            let mut nodes = world.query_filtered::<Entity, With<ComputedNode>>();
            changes.entities.extend(nodes.iter(world));
            return changes;
        };
        let this = world.change_tick();
        // Bevy writes these every time.
        #[cfg(feature = "gpu")]
        {
            self.ignore::<PreviousViewData>(world);
            self.ignore::<Cascades>(world);
            self.ignore::<Clusters>(world);
        }
        self.ignore::<Inherited<ComputedUiRenderTargetInfo>>(world);
        self.ignore::<Inherited<ComputedUiTargetCamera>>(world);
        self.ignore::<Propagate<ComputedUiRenderTargetInfo>>(world);
        self.ignore::<Propagate<ComputedUiTargetCamera>>(world);
        self.ignore::<CascadesFrusta>(world);
        self.ignore::<CascadesVisibleEntities>(world);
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
        // Those of the screenshots.
        self.ignore::<Screenshot>(world);
        self.ignore::<Capturing>(world);
        self.ignore::<Captured>(world);
        self.ignore::<Parts>(world);
        self.ignore::<ObservedBy>(world);
        self.ignore::<Observer>(world);
        for (id, messages) in world.removed_components().iter() {
            // Resources are taken out of the world for a while when they are used.
            let is_resource = world.resource_entities().get(*id).is_some();
            if is_resource || self.ignored.contains(id) {
                continue;
            }
            for message in messages.iter_current_update_messages() {
                changes.entities.insert(Entity::from(message.clone()));
            }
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
        let is_new = |tick: &UnsafeCell<Tick>| {
            // SAFETY: Nothing else uses the world.
            unsafe { *tick.get() }.is_newer_than(last, this)
        };
        // Several archetypes can share one.
        let mut seen = HashSet::new();
        for archetype in world.archetypes().iter().filter(|a| !is_skipped(a)) {
            // Rare components aren't in tables.
            for id in archetype.sparse_set_components() {
                let Some(set) = world.storages().sparse_sets.get(id) else {
                    continue;
                };
                if self.ignored.contains(&id) {
                    continue;
                }
                let entities = archetype.entities().iter().map(|e| e.id());
                let new = entities.filter(|e| set.get_changed_tick(*e).is_some_and(is_new));
                changes.entities.extend(new);
            }
            let Some(table) = tables.get(archetype.table_id()) else {
                continue;
            };
            if !seen.insert(archetype.table_id().as_usize()) {
                continue;
            }
            for id in archetype.table_components() {
                if self.ignored.contains(&id) {
                    continue;
                }
                let ticks = table.get_changed_ticks_slice_for(id).unwrap_or_default();
                let new = ticks.iter().enumerate().filter(|(_, tick)| is_new(tick));
                changes
                    .entities
                    .extend(new.map(|(row, _)| table.entities()[row]));
            }
        }
        changes
    }

    fn ignore<C: Component>(&mut self, world: &World) {
        self.ignored.extend(world.component_id::<C>());
    }
}

/// Someone wants a frame, even if it looks the same.
fn is_asked_for(world: &mut World) -> bool {
    let mut screenshots = world.query_filtered::<(), (With<Screenshot>, Without<Capturing>)>();
    screenshots.iter(world).next().is_some()
        || !world.resource::<FrameRequests>().visible.is_empty()
}

/// Whether someone has said that everything has to be drawn
fn take_wish(world: &World) -> bool {
    let needs_frame = &world.resource::<NeedsFrame>().0;
    needs_frame.swap(false, Ordering::Relaxed)
        || has_messages::<WindowOccluded>(world)
        || has_new_shader(world)
}

#[cfg(feature = "gpu")]
fn has_new_shader(world: &World) -> bool {
    has_messages::<AssetEvent<Shader>>(world)
}

#[cfg(not(feature = "gpu"))]
fn has_new_shader(_: &World) -> bool {
    false
}

fn has_screenshots(world: &World) -> bool {
    !world.resource::<ScreenshotRequests>().0.is_empty()
}

fn has_other_picture(world: &World) -> bool {
    world.resource::<Conversions>().is_waiting()
        || has_messages::<AssetEvent<Image>>(world)
        || has_messages::<AssetEvent<Mesh>>(world)
        || has_messages::<AssetEvent<StandardMaterial>>(world)
        || has_messages::<AssetEvent<GroupMaterial>>(world)
        || has_messages::<AssetEvent<ReliefMaterial>>(world)
        || has_messages::<AssetEvent<EdgesMaterial>>(world)
        || has_messages::<AssetEvent<MatterMaterial>>(world)
        || has_messages::<AssetEvent<SplashMaterial>>(world)
        || has_messages::<AssetEvent<TextureAtlasLayout>>(world)
}

fn has_messages<M: Message>(world: &World) -> bool {
    let messages = world.get_resource::<Messages<M>>();
    messages.is_some_and(|m| m.iter_current_update_messages().next().is_some())
}

fn wake(world: &World) {
    if let Some(waker) = world.get_resource::<Waker>() {
        waker.wake();
    }
}

/// Update once more in a moment, even if nothing happens.
fn wake_later(world: &World) {
    if let Some(waker) = world.get_resource::<Waker>() {
        wake_after(waker, CORRECTED_AFTER);
    }
}

/// Update once more after that time.
pub fn wake_after(waker: &Waker, time: Duration) {
    let waker = waker.clone();
    let wake = move || {
        std::thread::sleep(time);
        waker.wake();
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
        world.init_resource::<ScreenshotRequests>();
        world.init_resource::<Drawn>();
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
        let new = world.resource::<Drawn>().new;
        world.resource_mut::<FrameRequests>().visible.push(1);
        assert!(last.needs_frame(&mut world));
        assert_eq!(world.resource::<Drawn>().new, new, "it looks the same");
        world.resource_mut::<FrameRequests>().visible.clear();
        world.clear_trackers();

        let screenshot = world.spawn(Screenshot::primary_window()).id();
        assert!(last.needs_frame(&mut world), "a screenshot");
        world.entity_mut(screenshot).insert(Capturing);
        assert!(!last.needs_frame(&mut world), "it is on its way");
        world.despawn(screenshot);
        assert!(!last.needs_frame(&mut world), "it is done");
        assert_eq!(world.resource::<Drawn>().new, new, "it looks the same");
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
