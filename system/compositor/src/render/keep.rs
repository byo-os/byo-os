//! Which groups and layers have to be drawn again.
//!
//! Each has a texture of its own, which stays as it is until something is drawn into it. So in most frames, only a
//! few have to be: if someone scrolls in a window, it is that one, and what it is in. [`super::skip`] finds out what has
//! changed since the last frame, and [`Redraw`] is what that means for the cameras. The others are left out in the
//! render world.
//!
//! The main camera always draws, but only the parts of its picture that aren't as they were, see [`Damage`] and
//! `ui_pass` in [`super::backdrop`]. What was there before is kept in a texture. If something should be missed, it is only wrong for a moment, as everything is
//! drawn again [now and then](ALL_AFTER), and once more when nothing changes any longer.
//!
//! `BYO_REDRAW=all` turns this off, and with `BYO_REDRAW=strict`, nothing is put right, so that one sees what was missed.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use bevy::ecs::change_detection::Tick;
use bevy::ecs::entity::{EntityHashMap, EntityHashSet};
use bevy::prelude::*;
use bevy::text::{FontAtlasSet, TextLayoutInfo};
use bevy::ui::{CalculatedClip, ComputedStackIndex, ComputedUiTargetCamera, UiGlobalTransform};
#[cfg(feature = "gpu")]
use bevy::{
    render::camera::{SortedCameras, sort_cameras},
    render::sync_world::MainEntity,
    render::{Extract, ExtractSchedule, Render, RenderApp, RenderSystems},
};

use super::edges::EdgesMaterial;
use super::group::{Backdrop, Group, GroupMaterial, ShadowBlur, aabb, clipped, shadow_extent};
use super::matter::MatterMaterial;
use super::mirror::Mirror;
use super::relief::ReliefMaterial;
use super::splash::SplashMaterial;
#[cfg(feature = "gpu")]
use super::{group::GroupOrigin, layer::LayerRender};
use crate::buffer::Conversions;
use crate::gpu::{MaterialNode, UiMaterial};
use crate::screens::MainCamera;
use crate::text::sharp::Pictures;

/// After how long everything is drawn again, even if only some of it has changed all the time
const ALL_AFTER: Duration = Duration::from_millis(500);

/// As many frames have to be between, so that this never is what takes most of the time
const FEW_FRAMES: u32 = 30;

/// Of texts that are higher than this in logical pixels, there is more than one line.
const MAX_INK: f32 = 96.0;

/// What has to be drawn in this frame
#[derive(Resource, Debug, Clone, PartialEq)]
pub enum Redraw {
    All,
    Only(Parts),
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Parts {
    /// Those of groups and layers that have to draw
    cameras: EntityHashSet,
    pub damage: Damage,
}

/// What of the main camera's picture isn't as it was
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Damage {
    /// In physical pixels of the window. None of them overlap.
    pub rects: Vec<Rect>,
    /// What glass sees that has to be captured again, and the shadows of groups that have to be blurred again
    pub captures: HashSet<AssetId<Image>>,
}

#[cfg(feature = "gpu")]
impl Redraw {
    fn has(&self, camera: Entity) -> bool {
        match self {
            Self::All => true,
            Self::Only(parts) => parts.cameras.contains(&camera),
        }
    }
}

/// More of them would mean to go through all that is drawn more often.
const MAX_RECTS: usize = 3;

impl Damage {
    fn add(&mut self, rect: Rect) {
        // Half of a pixel is one, too, and smooth edges can reach into the next.
        let mut rect = Rect::from_corners(rect.min.floor() - 1.0, rect.max.ceil() + 1.0);
        while let Some(at) = self.rects.iter().position(|r| touch(r, &rect)) {
            rect = rect.union(self.rects.swap_remove(at));
        }
        self.rects.push(rect);
        if self.rects.len() > MAX_RECTS {
            let (a, b) = self.closest();
            let (b, a) = (self.rects.swap_remove(b), self.rects.swap_remove(a));
            self.add_exactly(a.union(b));
        }
    }

    fn add_exactly(&mut self, mut rect: Rect) {
        while let Some(at) = self.rects.iter().position(|r| touch(r, &rect)) {
            rect = rect.union(self.rects.swap_remove(at));
        }
        self.rects.push(rect);
    }

    /// The two that waste the least if they are one, the first one before the second
    fn closest(&self) -> (usize, usize) {
        let area = |r: &Rect| r.width() * r.height();
        let pairs = (0..self.rects.len()).flat_map(|b| (0..b).map(move |a| (a, b)));
        let waste = |&(a, b): &(usize, usize)| {
            let (a, b) = (&self.rects[a], &self.rects[b]);
            area(&a.union(*b)) - area(a) - area(b)
        };
        let least = pairs.min_by(|a, b| waste(a).total_cmp(&waste(b)));
        least.unwrap_or((0, 1))
    }
}

/// Whether they have a pixel in common
fn touch(a: &Rect, b: &Rect) -> bool {
    a.min.x < b.max.x && b.min.x < a.max.x && a.min.y < b.max.y && b.min.y < a.max.y
}

pub struct KeepPlugin;

impl Plugin for KeepPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(Redraw::All);
        #[cfg(feature = "gpu")]
        if let Some(render_app) = app.get_sub_app_mut(RenderApp) {
            render_app
                .init_resource::<Kept>()
                .init_resource::<Changed>()
                .add_systems(ExtractSchedule, extract)
                .add_systems(
                    Render,
                    leave_out
                        .in_set(RenderSystems::CreateViews)
                        .after(sort_cameras),
                );
        }
    }
}

/// In the render world: the cameras whose textures are still right
#[cfg(feature = "gpu")]
#[derive(Resource, Default)]
struct Kept(EntityHashSet);

/// In the render world: what of the main picture has to be drawn
#[cfg(feature = "gpu")]
#[derive(Resource, Default)]
pub struct Changed {
    /// `None` if it is everything
    pub damage: Option<Damage>,
    /// Each frame has one more. If the picture is older than the last one, something is missing in it.
    pub frame: u64,
    /// The main camera
    pub main: Option<MainEntity>,
}

#[cfg(feature = "gpu")]
fn extract(
    mut kept: ResMut<Kept>,
    mut changed: ResMut<Changed>,
    redraw: Extract<Res<Redraw>>,
    groups: Extract<Query<Entity, With<GroupOrigin>>>,
    layers: Extract<Query<&LayerRender>>,
    main: Extract<Query<Entity, With<MainCamera>>>,
) {
    changed.main = main.single().ok().map(MainEntity::from);
    changed.frame += 1;
    changed.damage = match &**redraw {
        Redraw::All => None,
        Redraw::Only(parts) => Some(parts.damage.clone()),
    };
    kept.0.clear();
    let cameras = groups.iter().chain(layers.iter().map(|l| l.camera));
    kept.0.extend(cameras.filter(|camera| !redraw.has(*camera)));
}

#[cfg(feature = "gpu")]
fn leave_out(kept: Res<Kept>, mut sorted: ResMut<SortedCameras>, entities: Query<&MainEntity>) {
    if kept.0.is_empty() {
        return;
    }
    let is_kept = |camera| entities.get(camera).is_ok_and(|e| kept.0.contains(&e.id()));
    sorted.0.retain(|camera| !is_kept(camera.entity));
}

/// What has changed since the last frame
#[derive(Default)]
pub struct Changes {
    /// Something that can be anywhere
    pub is_all: bool,
    /// Nothing has changed, but what may have been missed is put right.
    pub is_late: bool,
    pub entities: EntityHashSet,
}

/// Something that is drawn
#[derive(Clone, Copy, Debug, PartialEq)]
struct Extent {
    camera: Entity,
    rect: Rect,
    /// Its place among all others: higher ones are on top.
    z: u32,
}

/// Decides what has to be drawn.
pub struct Keeper {
    is_off: bool,
    is_strict: bool,
    all: Option<Instant>,
    /// How many frames there were since then
    frames: u32,
    /// Where everything was in the last frame, as it isn't there any more
    extents: EntityHashMap<Extent>,
}

impl Default for Keeper {
    fn default() -> Self {
        let wish = std::env::var("BYO_REDRAW").unwrap_or_default();
        Self {
            is_off: wish == "all",
            is_strict: wish == "strict",
            all: None,
            frames: 0,
            extents: EntityHashMap::default(),
        }
    }
}

impl Keeper {
    /// Note what has to be drawn in the frame that comes now.
    pub fn note(&mut self, world: &mut World, mut changes: Changes, last: Option<Tick>) {
        if self.is_off {
            return;
        }
        let now = Instant::now();
        self.frames += 1;
        let is_due = match self.all {
            Some(all) => self.frames > FEW_FRAMES && now - all >= ALL_AFTER,
            None => true,
        };
        let is_repaired = (is_due || changes.is_late) && !self.is_strict;
        let is_all = is_repaired || changes.is_all;
        // Whoever has another picture has changed, too.
        let is_known = add_assets(world, &mut changes.entities);
        let mut content = Vec::new();
        for entity in changes.entities.iter().copied() {
            self.update(world, entity, &mut content);
        }
        let cameras = changes.entities.iter().copied();
        let cameras = cameras.filter(|e| world.get::<Camera>(*e).is_some());
        let cameras = cameras.collect();
        let last = last.filter(|_| is_known && !is_all);
        let parts = last.and_then(|last| self.find(world, cameras, content, last));
        if parts.is_none() {
            self.all = Some(now);
            self.frames = 0;
        }
        debug!(
            due = is_due,
            all = changes.is_all,
            "to draw again: {parts:?}"
        );
        world.insert_resource(parts.map_or(Redraw::All, Redraw::Only));
    }

    /// Note where something is now. What has changed is there, and where it was.
    fn update(&mut self, world: &World, entity: Entity, content: &mut Vec<Extent>) {
        let Some(entity) = drawn_as(world, entity) else {
            content.extend(self.extents.remove(&entity));
            return;
        };
        let new = extent(world, entity);
        let old = match new {
            Some(new) => self.extents.insert(entity, new),
            None => self.extents.remove(&entity),
        };
        content.extend(old);
        content.extend(new.filter(|new| Some(*new) != old));
    }

    /// What has to be drawn, or `None` if that could be all
    fn find(
        &self,
        world: &mut World,
        mut cameras: EntityHashSet,
        mut content: Vec<Extent>,
        last: Tick,
    ) -> Option<Parts> {
        cameras.extend(content.iter().map(|e| e.camera));
        let this = world.change_tick();
        let mut captures = HashSet::new();
        let mut shadows = world.query::<(Entity, Ref<ShadowBlur>)>();
        let shadows: EntityHashMap<_> = (shadows.iter(world))
            .map(|(entity, shadow)| {
                if shadow.last_changed().is_newer_than(last, this) {
                    captures.insert(shadow.image.id());
                }
                (entity, shadow.image.id())
            })
            .collect();
        let mut mirrors = world.query::<(Entity, Ref<Mirror>)>();
        let mirrors = mirrors.iter(world).filter_map(|(viewer, mirror)| {
            let source = mirror.camera()?;
            // It has another size, for example, so what it shows is needed.
            if mirror.last_changed().is_newer_than(last, this) {
                cameras.insert(source);
            }
            Some((source, viewer))
        });
        let mut shown: Vec<_> = mirrors.collect();
        let mut groups = world.query::<&Group>();
        shown.extend(groups.iter(world).map(|g| (g.camera, g.stand_in)));
        // Whatever shows the texture of another one has to draw, too.
        while let Some(at) = shown.iter().position(|(inner, _)| cameras.contains(inner)) {
            let (_, by) = shown.swap_remove(at);
            captures.extend(shadows.get(&by));
            if let Some(extent) = self.extents.get(&by) {
                cameras.insert(extent.camera);
                content.push(*extent);
            }
        }
        let mut main = world.query_filtered::<Entity, With<MainCamera>>();
        let main = main.single(world).ok()?;
        content.retain(|e| e.camera == main && !e.rect.is_empty());
        let mut damage = self.damage(world, main, content, last);
        damage.captures.extend(captures);
        Some(Parts { cameras, damage })
    }

    /// What of the main picture isn't as it was, with the glass that shows some of that
    fn damage(
        &self,
        world: &mut World,
        main: Entity,
        mut content: Vec<Extent>,
        last: Tick,
    ) -> Damage {
        let this = world.change_tick();
        let mut damage = Damage::default();
        let mut glass = world.query::<(Entity, Ref<Backdrop>)>();
        let glass = glass.iter(world).filter_map(|(entity, backdrop)| {
            let extent = self.extents.get(&entity)?;
            (extent.camera == main).then_some((backdrop, *extent))
        });
        let mut glass: Vec<_> = glass.collect();
        glass.sort_by_key(|(backdrop, _)| backdrop.level);
        for level in glass.chunk_by(|a, b| a.0.level == b.0.level) {
            let is_seen = |(backdrop, extent): &&(Ref<Backdrop>, Extent)| {
                if backdrop.last_changed().is_newer_than(last, this) {
                    return true;
                }
                let mut below = content.iter().filter(|c| c.z < extent.z);
                below.any(|c| touch(&c.rect, &backdrop.region))
            };
            for (backdrop, _) in level.iter().filter(is_seen) {
                // What is behind it is only there again once it was drawn.
                damage.add(backdrop.region);
                (damage.captures).extend(backdrop.images().map(|i| i.0.id()));
            }
            // Others can use the same capture.
            let uses = |b: &Backdrop| b.images().any(|i| damage.captures.contains(&i.0.id()));
            let new = level.iter().filter(|(b, _)| uses(b));
            let new: Vec<_> = new.map(|(_, extent)| *extent).collect();
            content.extend(new);
        }
        for extent in content {
            damage.add(extent.rect);
        }
        damage
    }
}

/// What is drawn for an entity, if anything. Parts of a text are drawn with it.
fn drawn_as(world: &World, entity: Entity) -> Option<Entity> {
    let mut at = Some(entity);
    while let Some(entity) = at {
        if world.get::<ComputedUiTargetCamera>(entity).is_some() {
            return Some(entity);
        }
        at = world.get::<ChildOf>(entity).map(ChildOf::parent);
    }
    None
}

/// Where something is drawn, with what reaches beyond it
fn extent(world: &World, entity: Entity) -> Option<Extent> {
    let entity = world.get_entity(entity).ok()?;
    let camera = entity.get::<ComputedUiTargetCamera>()?.get()?;
    let node = entity.get::<ComputedNode>()?;
    let transform = entity.get::<UiGlobalTransform>()?;
    let z = entity.get::<ComputedStackIndex>().map_or(0, |i| i.0);
    let is_visible = entity.get::<InheritedVisibility>().is_some_and(|v| v.get());
    let shadow = (entity.get::<BoxShadow>()).map_or(0.0, |s| shadow_extent(s, node));
    let line = node.outline_width() + node.outline_offset();
    let mut half = node.size / 2.0 + shadow.max(line);
    if let Some(text) = entity.get::<TextLayoutInfo>() {
        // It can be larger than its node, and letters larger than their lines.
        let more = (text.size - node.size).max(Vec2::ZERO);
        let ink = text.size.y.min(MAX_INK * text.scale_factor) * 0.4 + 2.0;
        half += more + ink;
        if let Some(shadow) = entity.get::<TextShadow>() {
            half += shadow.offset.abs() * text.scale_factor;
        }
    }
    let rect = match is_visible {
        true => clipped(aabb(transform, half), entity.get::<CalculatedClip>()),
        false => Rect::EMPTY,
    };
    Some(Extent { camera, rect, z })
}

/// Add what shows an image or material that has changed. Returns `false` if that could be anything.
fn add_assets(world: &mut World, entities: &mut EntityHashSet) -> bool {
    add_materials::<GroupMaterial>(world, entities);
    add_materials::<ReliefMaterial>(world, entities);
    add_materials::<EdgesMaterial>(world, entities);
    add_materials::<MatterMaterial>(world, entities);
    add_materials::<SplashMaterial>(world, entities);
    let mut new = changed_assets::<Image>(world);
    let conversions = world.get_resource::<Conversions>();
    new.extend(conversions.iter().flat_map(|c| c.images()));
    if new.is_empty() {
        return true;
    }
    // What was in the picture of characters is still there, and texts with new ones have changed themselves.
    let larger = world.get_resource::<Pictures>().map(Pictures::atlases);
    for fonts in world
        .get_resource::<FontAtlasSet>()
        .into_iter()
        .chain(larger)
    {
        let atlases = fonts.values().flatten();
        let atlases: Vec<_> = atlases.map(|a| a.texture.id()).collect();
        new.retain(|id| !atlases.contains(id));
    }
    let mut nodes = world.query::<(Entity, &ImageNode)>();
    let mut found = HashSet::new();
    for (entity, image) in nodes.iter(world) {
        if new.contains(&image.image.id()) {
            found.insert(image.image.id());
            entities.insert(entity);
        }
    }
    new.iter().all(|id| found.contains(id))
}

fn add_materials<M: UiMaterial>(world: &mut World, entities: &mut EntityHashSet) {
    let new = changed_assets::<M>(world);
    if new.is_empty() {
        return;
    }
    let mut nodes = world.query::<(Entity, &MaterialNode<M>)>();
    let nodes = nodes.iter(world).filter(|(_, m)| new.contains(&m.0.id()));
    entities.extend(nodes.map(|(entity, _)| entity));
}

fn changed_assets<A: Asset>(world: &World) -> Vec<AssetId<A>> {
    let Some(messages) = world.get_resource::<Messages<AssetEvent<A>>>() else {
        return Vec::new();
    };
    let messages = messages.iter_current_update_messages();
    let new = messages.filter_map(|m| match m {
        AssetEvent::Added { id } | AssetEvent::Modified { id } => Some(*id),
        _ => None,
    });
    new.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn damage_never_overlaps() {
        let rect = |x: f32, y: f32| Rect::new(x, y, x + 10.0, y + 10.0);
        let mut damage = Damage::default();
        damage.add(rect(0.0, 0.0));
        // It is a bit larger, for smooth edges.
        assert_eq!(damage.rects, [Rect::new(-1.0, -1.0, 11.0, 11.0)]);
        damage.add(rect(50.0, 0.0));
        damage.add(rect(0.0, 500.0));
        assert_eq!(damage.rects.len(), 3);
        // Those that are close become one.
        damage.add(rect(500.0, 500.0));
        assert_eq!(damage.rects.len(), 3);
        let first = Rect::new(-1.0, -1.0, 61.0, 11.0);
        assert!(damage.rects.contains(&first), "{:?}", damage.rects);
        // What is over several of them joins them.
        damage.add(Rect::new(0.0, 0.0, 600.0, 600.0));
        assert_eq!(damage.rects.len(), 1);
    }

    #[test]
    fn edges_that_meet_have_no_pixel_in_common() {
        let left = Rect::new(0.0, 0.0, 10.0, 10.0);
        assert!(!touch(&left, &Rect::new(10.0, 0.0, 20.0, 10.0)));
        assert!(touch(&left, &Rect::new(9.0, 9.0, 20.0, 20.0)));
        assert!(!touch(&left, &Rect::EMPTY));
    }

    fn node(world: &mut World, camera: Entity, x: f32, z: u32) -> Entity {
        let node = ComputedNode {
            size: Vec2::splat(20.0),
            ..default()
        };
        let place = UiGlobalTransform::from_translation(Vec2::new(x, 50.0));
        let target = super::super::group::target_camera(camera);
        let visible = InheritedVisibility::VISIBLE;
        (world.spawn((node, place, target, ComputedStackIndex(z), visible))).id()
    }

    #[test]
    fn what_moves_is_drawn_where_it_was_and_where_it_is() {
        let mut world = World::new();
        let main = world.spawn((Camera::default(), MainCamera)).id();
        let moved = node(&mut world, main, 50.0, 1);
        let glass = node(&mut world, main, 300.0, 5);
        let mut keeper = Keeper::default();
        let mut last = world.change_tick();
        let mut note = |world: &mut World, entities: &[Entity]| {
            let changes = Changes {
                entities: entities.iter().copied().collect(),
                ..default()
            };
            let now = world.increment_change_tick();
            keeper.note(world, changes, Some(last));
            last = now;
            world.resource::<Redraw>().clone()
        };
        assert_eq!(note(&mut world, &[moved, glass]), Redraw::All, "the first");
        let mut damage = |world: &mut World, entities: &[Entity]| match note(world, entities) {
            Redraw::Only(parts) => parts.damage,
            Redraw::All => panic!("not everything"),
        };
        assert_eq!(damage(&mut world, &[]), Damage::default());
        let image = Handle::Uuid(bevy::asset::uuid::Uuid::from_u128(1), default());
        world.entity_mut(glass).insert(Backdrop {
            image,
            region: Rect::new(250.0, 0.0, 350.0, 100.0),
            blur: 5.0,
            reflection: None,
            is_coarse: false,
            level: 0,
        });
        let new = damage(&mut world, &[glass]);
        assert_eq!(new.captures.len(), 1, "it is new");
        // Nothing that the glass shows
        let to = |x| UiGlobalTransform::from_translation(Vec2::new(x, 50.0));
        world.entity_mut(moved).insert(to(150.0));
        let new = damage(&mut world, &[moved]);
        assert!(new.captures.is_empty());
        assert_eq!(new.rects.len(), 2, "{new:?}");
        // Now it is behind it.
        world.entity_mut(moved).insert(to(255.0));
        let new = damage(&mut world, &[moved]);
        assert_eq!(new.captures.len(), 1);
        // In front of it, it doesn't matter.
        world.entity_mut(moved).insert(ComputedStackIndex(9));
        damage(&mut world, &[moved]);
        world.entity_mut(moved).insert(to(260.0));
        assert!(damage(&mut world, &[moved]).captures.is_empty());
        // It is gone.
        world.despawn(moved);
        let new = damage(&mut world, &[moved]);
        assert_eq!(new.rects, [Rect::new(249.0, 39.0, 271.0, 61.0)]);
        assert_eq!(damage(&mut world, &[moved]), Damage::default());
    }
}
