//! Which plane is in front of which one. Bevy sorts what is transparent, as all of our planes are, by where its middle is.
//! But it only looks that up when it gets a new mesh or material, often before the plane has been moved there, and keeps it,
//! so planes would stay in the order in which they happen to be in its list. This tells it in each frame.

use bevy::core_pipeline::core_3d::{Transparent3d, TransparentSortingInfo3d};
use bevy::ecs::entity::EntityHashMap;
use bevy::pbr::Transmissive3d;
use bevy::prelude::*;
use bevy::render::render_phase::{SortedPhaseItem, ViewSortedRenderPhases, sort_phase_system};
use bevy::render::{Extract, ExtractSchedule, Render, RenderApp, RenderSystems};

use crate::components::LayerPlane;
use crate::render::layer::LayerRender;

pub struct StackPlugin;

impl Plugin for StackPlugin {
    fn build(&self, app: &mut App) {
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        render_app
            .init_resource::<Middles>()
            .add_systems(ExtractSchedule, extract);
        add_to::<Transparent3d>(render_app);
        add_to::<Transmissive3d>(render_app);
    }
}

fn add_to<I: Plane>(render_app: &mut SubApp) {
    render_app.add_systems(
        Render,
        put_in_place::<I>
            .in_set(RenderSystems::PhaseSort)
            .after(RenderSystems::Queue)
            .before(sort_phase_system::<I>),
    );
}

/// In the render world: where the middle of each plane is, and which one it is in the list of all layers. Those that are as far
/// away as each other are in that order, as without a GPU.
#[derive(Resource, Default)]
struct Middles(EntityHashMap<(usize, Vec3)>);

type Planes<'w, 's> = Query<'w, 's, &'static GlobalTransform, With<LayerPlane>>;

fn middles(layers: &Query<&LayerRender>, planes: &Planes) -> Middles {
    let all = layers.iter().enumerate();
    let found = all.filter_map(|(number, layer)| {
        let place = planes.get(layer.plane).ok()?;
        Some((layer.plane, (number, place.translation())))
    });
    Middles(found.collect())
}

fn extract(
    mut extracted: ResMut<Middles>,
    layers: Extract<Query<&LayerRender>>,
    planes: Extract<Planes>,
) {
    *extracted = middles(&layers, &planes);
}

/// What Bevy sorts, and can be a plane
trait Plane: SortedPhaseItem {
    fn sorting_info(&mut self) -> &mut TransparentSortingInfo3d;
}

impl Plane for Transparent3d {
    fn sorting_info(&mut self) -> &mut TransparentSortingInfo3d {
        &mut self.sorting_info
    }
}

impl Plane for Transmissive3d {
    fn sorting_info(&mut self) -> &mut TransparentSortingInfo3d {
        &mut self.sorting_info
    }
}

fn put_in_place<I: Plane>(middles: Res<Middles>, mut phases: ResMut<ViewSortedRenderPhases<I>>) {
    for phase in phases.values_mut() {
        for item in phase.items.values_mut() {
            let middle = middles.0.get(&item.main_entity().id());
            if let (Some((_, middle)), TransparentSortingInfo3d::Sorted { mesh_center, .. }) =
                (middle, item.sorting_info())
            {
                *mesh_center = *middle;
            }
        }
        // Bevy leaves those that are as far away as each other in this order.
        phase.items.sort_by_key(|(_, entity), _| {
            let found = middles.0.get(&entity.id());
            found.map_or(usize::MAX, |(number, _)| *number)
        });
    }
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;
    use bevy::render::render_phase::{DrawFunctionId, PhaseItemExtraIndex};
    use bevy::render::render_resource::{CachedRenderPipelineId, TextureFormat};
    use bevy::render::sync_world::MainEntity;
    use bevy::render::view::{ColorGrading, ExtractedView, RetainedViewEntity};

    use super::*;
    use crate::gpu::{MeshMaterial3d, StandardMaterial};
    use crate::tests::{STACKS, app, find, send};

    /// As Bevy has it after it was queued: with a wrong middle
    fn item(plane: Entity, depth_bias: f32) -> Transparent3d {
        Transparent3d {
            sorting_info: TransparentSortingInfo3d::Sorted {
                mesh_center: Vec3::ZERO,
                depth_bias,
            },
            distance: 0.0,
            pipeline: CachedRenderPipelineId::INVALID,
            entity: (Entity::PLACEHOLDER, MainEntity::from(plane)),
            draw_function: DrawFunctionId(0),
            batch_range: 0..1,
            extra_index: PhaseItemExtraIndex::None,
            indexed: true,
        }
    }

    #[test]
    fn planes_are_sorted_by_where_they_are_now() {
        let mut app = app();
        let view = RetainedViewEntity::new(MainEntity::from(Entity::PLACEHOLDER), None, 0);
        let mut render = World::new();
        render.init_resource::<ViewSortedRenderPhases<Transparent3d>>();
        render.spawn(ExtractedView {
            retained_view_entity: view,
            clip_from_view: Mat4::IDENTITY,
            world_from_view: GlobalTransform::from_xyz(0.0, 0.0, 10.0),
            clip_from_world: None,
            target_format: TextureFormat::Rgba8Unorm,
            viewport: UVec4::ZERO,
            color_grading: ColorGrading::default(),
            invert_culling: false,
        });
        for (step, order) in STACKS {
            send(&mut app, step);
            let planes = ["back", "a", "c"].map(|id| {
                let layer = find(&app, id).expect("it is there");
                (id, app.world().get::<LayerRender>(layer).unwrap().plane)
            });
            let mut phases = render.resource_mut::<ViewSortedRenderPhases<Transparent3d>>();
            let phase = phases.entry(view).or_default();
            // In the opposite order, as Bevy had them
            for (_, plane) in planes.iter().rev() {
                let material = app.world().get::<MeshMaterial3d<StandardMaterial>>(*plane);
                let materials = app.world().resource::<Assets<StandardMaterial>>();
                let material = materials.get(&material.unwrap().0).unwrap();
                phase.add_retained(item(*plane, material.depth_bias));
            }
            let found = (app.world_mut())
                .run_system_once(|layers: Query<&LayerRender>, planes: Planes| {
                    middles(&layers, &planes)
                })
                .unwrap();
            render.insert_resource(found);
            render
                .run_system_once(put_in_place::<Transparent3d>)
                .unwrap();
            render
                .run_system_once(sort_phase_system::<Transparent3d>)
                .unwrap();
            let phases = render.resource::<ViewSortedRenderPhases<Transparent3d>>();
            let sorted = phases[&view].items.keys().map(|(_, plane)| {
                let found = planes.iter().find(|(_, p)| *p == plane.id());
                found.expect("it is one of them").0
            });
            assert_eq!(sorted.collect::<Vec<_>>(), order, "{step}");
        }
    }
}
