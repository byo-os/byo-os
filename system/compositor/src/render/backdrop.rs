//! The render world's side of [groups](super::group): rendering each at its place,
//! and capturing what is behind glass.
//!
//! Bevy draws all UI of a camera in one render pass, in which nothing can look at
//! what is drawn already. [`ui_pass`] replaces that. It interrupts the pass where
//! the first glass of a level comes, blurs what is there into the textures of all
//! glass of that level, and goes on. UI without glass is drawn as before.
//!
//! Shadows of groups are blurred the same way, but from what is in the group, before the pass.

use bevy::asset::{embedded_asset, load_embedded_asset};
use bevy::core_pipeline::FullscreenShader;
use bevy::core_pipeline::{Core2d, Core2dSystems, Core3d, Core3dSystems, upscaling::upscaling};
use bevy::ecs::schedule::ScheduleCleanupPolicy;
use bevy::prelude::*;
use bevy::render::camera::ExtractedCamera;
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_phase::ViewSortedRenderPhases;
use bevy::render::render_resource::binding_types::{sampler, texture_2d, uniform_buffer};
use bevy::render::render_resource::*;
use bevy::render::renderer::{RenderContext, RenderDevice, RenderQueue, ViewQuery};
use bevy::render::sync_world::{MainEntity, MainEntityHashMap};
use bevy::render::texture::{CachedTexture, GpuImage, TextureCache};
use bevy::render::view::{ExtractedView, ViewTarget};
use bevy::render::{Extract, ExtractSchedule, Render, RenderApp, RenderStartup, RenderSystems};
use bevy::ui::ComputedUiTargetCamera;
use bevy::ui_render::{TransparentUi, UiCameraView, UiMaterialPlugin, UiViewTarget};

use super::group::{Backdrop, GroupMaterial, GroupOrigin, ShadowBlur, blur_step};
use super::relief::ReliefMaterial;

pub struct GroupPlugin;

impl Plugin for GroupPlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "group.wgsl");
        embedded_asset!(app, "blur.wgsl");
        embedded_asset!(app, "relief.wgsl");
        app.add_plugins((
            UiMaterialPlugin::<GroupMaterial>::default(),
            UiMaterialPlugin::<ReliefMaterial>::default(),
        ));

        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        render_app
            .init_resource::<Origins>()
            .init_resource::<Backdrops>()
            .init_resource::<Shadows>()
            .add_systems(RenderStartup, init_blur_pipeline)
            .add_systems(
                ExtractSchedule,
                (extract_origins, extract_backdrops, extract_shadows),
            )
            .add_systems(
                Render,
                (
                    move_group_views.in_set(RenderSystems::CreateViews),
                    prepare_blurs.in_set(RenderSystems::PrepareResources),
                ),
            )
            .add_systems(
                Core2d,
                ui_pass.after(Core2dSystems::PostProcess).before(upscaling),
            )
            .add_systems(
                Core3d,
                ui_pass.after(Core3dSystems::PostProcess).before(upscaling),
            );
    }

    /// Take out Bevy's own pass, which all plugins have been added for by now.
    fn finish(&self, app: &mut App) {
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        let world = render_app.world_mut();
        world.schedule_scope(Core2d, remove_bevys_ui_pass);
        world.schedule_scope(Core3d, remove_bevys_ui_pass);
    }
}

fn remove_bevys_ui_pass(world: &mut World, schedule: &mut Schedule) {
    let policy = ScheduleCleanupPolicy::RemoveSystemsOnly;
    let removed = schedule.remove_systems_in_set(bevy::ui_render::ui_pass, world, policy);
    // The UI would be drawn twice.
    assert!(matches!(removed, Ok(1)), "Bevy's UI pass: {removed:?}");
}

/// Where the textures of groups are, by camera.
#[derive(Resource, Default)]
struct Origins(MainEntityHashMap<Vec2>);

fn extract_origins(mut origins: ResMut<Origins>, cameras: Extract<Query<(Entity, &GroupOrigin)>>) {
    origins.0.clear();
    let cameras = cameras.iter().map(|(e, o)| (MainEntity::from(e), o.0));
    origins.0.extend(cameras);
}

/// Bevy's UI cameras always show what is at the top left of the window.
fn move_group_views(
    origins: Res<Origins>,
    mut views: Query<&mut ExtractedView, With<UiViewTarget>>,
) {
    for mut view in &mut views {
        let Some(origin) = origins.0.get(&view.retained_view_entity.main_entity) else {
            continue;
        };
        let at = view.world_from_view.translation();
        view.world_from_view = GlobalTransform::from_xyz(at.x + origin.x, at.y + origin.y, at.z);
    }
}

/// What has to be captured, by stand-in.
#[derive(Resource, Default)]
struct Backdrops(MainEntityHashMap<BackdropRender>);

struct BackdropRender {
    backdrop: Backdrop,
    /// The camera that draws what is behind.
    target: MainEntity,
    prepared: Option<PreparedBlur>,
    prepared_reflection: Option<PreparedBlur>,
}

/// The shadows to blur.
#[derive(Resource, Default)]
struct Shadows(Vec<ShadowRender>);

struct ShadowRender {
    shadow: ShadowBlur,
    /// The camera that draws it.
    target: MainEntity,
    prepared: Option<PreparedBlur>,
}

fn extract_shadows(
    mut shadows: ResMut<Shadows>,
    stand_ins: Extract<Query<(&ShadowBlur, &ComputedUiTargetCamera, &InheritedVisibility)>>,
) {
    shadows.0.clear();
    let visible = stand_ins.iter().filter(|(.., visible)| visible.get());
    shadows.0.extend(visible.filter_map(|(shadow, target, _)| {
        Some(ShadowRender {
            shadow: shadow.clone(),
            target: target.get()?.into(),
            prepared: None,
        })
    }));
}

struct PreparedBlur {
    /// Uniforms of the horizontal and the vertical pass.
    uniforms: [Buffer; 2],
    /// What the first one draws into.
    between: CachedTexture,
}

fn extract_backdrops(
    mut backdrops: ResMut<Backdrops>,
    stand_ins: Extract<Query<(Entity, &Backdrop, &ComputedUiTargetCamera)>>,
) {
    backdrops.0.clear();
    backdrops
        .0
        .extend(stand_ins.iter().filter_map(|(entity, backdrop, target)| {
            let render = BackdropRender {
                backdrop: backdrop.clone(),
                target: target.get()?.into(),
                prepared: None,
                prepared_reflection: None,
            };
            Some((MainEntity::from(entity), render))
        }));
}

/// The same as in `blur.wgsl`.
#[derive(ShaderType)]
struct BlurParams {
    /// Position and size of what to blur, in pixels of the source.
    region: Vec4,
    /// One pixel in the direction to blur.
    direction: Vec2,
    /// Standard deviation in pixels of the source.
    sigma: f32,
    /// 1 if there is nothing around the source, instead of more of its edge.
    is_alone: f32,
}

const BLUR_FORMAT: TextureFormat = TextureFormat::Rgba16Float;

#[derive(Resource)]
struct BlurPipeline {
    layout: BindGroupLayoutDescriptor,
    sampler: Sampler,
    pipeline: CachedRenderPipelineId,
}

fn init_blur_pipeline(
    mut commands: Commands,
    device: Res<RenderDevice>,
    cache: Res<PipelineCache>,
    fullscreen: Res<FullscreenShader>,
    assets: Res<AssetServer>,
) {
    let layout = BindGroupLayoutDescriptor::new(
        "byo_blur",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::FRAGMENT,
            (
                texture_2d(TextureSampleType::Float { filterable: true }),
                sampler(SamplerBindingType::Filtering),
                uniform_buffer::<BlurParams>(false),
            ),
        ),
    );
    let sampler = device.create_sampler(&SamplerDescriptor {
        mag_filter: FilterMode::Linear,
        min_filter: FilterMode::Linear,
        ..default()
    });
    let pipeline = cache.queue_render_pipeline(RenderPipelineDescriptor {
        label: Some("byo_blur".into()),
        layout: vec![layout.clone()],
        vertex: fullscreen.to_vertex_state(),
        fragment: Some(FragmentState {
            shader: load_embedded_asset!(assets.as_ref(), "blur.wgsl"),
            targets: vec![Some(ColorTargetState {
                format: BLUR_FORMAT,
                blend: None,
                write_mask: ColorWrites::ALL,
            })],
            ..default()
        }),
        ..default()
    });
    commands.insert_resource(BlurPipeline {
        layout,
        sampler,
        pipeline,
    });
}

fn prepare_blurs(
    mut backdrops: ResMut<Backdrops>,
    mut shadows: ResMut<Shadows>,
    origins: Res<Origins>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    mut textures: ResMut<TextureCache>,
) {
    let mut prepare = |region: Rect, blur: f32, is_alone: bool| {
        let step = blur_step(blur);
        // Only the first pass reduces the width, and only the second the height.
        let between = Vec2::new(region.width() / step, region.height());
        let uniform = |region: Vec4, direction: Vec2| {
            let mut buffer = UniformBuffer::from(BlurParams {
                region,
                direction,
                sigma: blur,
                is_alone: is_alone.into(),
            });
            buffer.write_buffer(&device, &queue);
            buffer.buffer().expect("just written").clone()
        };
        let source = region.min.extend(region.width()).extend(region.height());
        let uniforms = [
            uniform(source, Vec2::X),
            uniform(Vec4::new(0.0, 0.0, between.x, between.y), Vec2::Y),
        ];
        let size = between.as_uvec2().max(UVec2::ONE);
        let between = textures.get(
            &device,
            TextureDescriptor {
                label: Some("byo_blur"),
                size: Extent3d {
                    width: size.x,
                    height: size.y,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format: BLUR_FORMAT,
                usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
        );
        PreparedBlur { uniforms, between }
    };
    for render in backdrops.0.values_mut() {
        let Backdrop { region, blur, .. } = render.backdrop;
        // The texture of what is behind begins at its own place.
        let origin = origins.0.get(&render.target).copied().unwrap_or_default();
        let region = Rect::from_corners(region.min - origin, region.max - origin);
        render.prepared = Some(prepare(region, blur, false));
        let reflection = render.backdrop.reflection.as_ref();
        render.prepared_reflection = reflection.map(|(_, blur)| prepare(region, *blur, false));
    }
    for render in &mut shadows.0 {
        render.prepared = Some(prepare(render.shadow.region, render.shadow.blur, true));
    }
}

/// Draw the UI of a camera, and capture what is behind glass on the way.
#[allow(clippy::too_many_arguments)]
fn ui_pass(
    world: &World,
    view: ViewQuery<&UiCameraView>,
    ui_views: Query<(&ExtractedView, &UiViewTarget)>,
    targets: Query<(&ViewTarget, &ExtractedCamera)>,
    phases: Res<ViewSortedRenderPhases<TransparentUi>>,
    backdrops: Res<Backdrops>,
    shadows: Res<Shadows>,
    images: Res<RenderAssets<GpuImage>>,
    blur: Res<BlurPipeline>,
    pipelines: Res<PipelineCache>,
    mut ctx: RenderContext,
) {
    let ui_view = view.into_inner().0;
    let Ok((view, target)) = ui_views.get(ui_view) else {
        return;
    };
    let Ok((target, camera)) = targets.get(target.0) else {
        return;
    };
    let Some(phase) = phases.get(&view.retained_view_entity) else {
        return;
    };
    if phase.items.is_empty() {
        return;
    }

    // Where the pass is interrupted, and the glass that needs it.
    let mut breaks: Vec<(usize, Vec<&BackdropRender>)> = Vec::new();
    if !backdrops.0.is_empty() {
        for (index, item) in phase.items.values().enumerate() {
            let Some(render) = backdrops.0.get(&item.entity.1) else {
                continue;
            };
            match breaks.last_mut() {
                Some((_, glass)) if glass[0].backdrop.level == render.backdrop.level => {
                    glass.push(render);
                }
                _ => breaks.push((index, vec![render])),
            }
        }
    }

    if let Some(pipeline) = pipelines.get_render_pipeline(blur.pipeline) {
        let camera = view.retained_view_entity.main_entity;
        for render in shadows.0.iter().filter(|s| s.target == camera) {
            if let (Some(prepared), Some(content), Some(image)) = (
                &render.prepared,
                images.get(&render.shadow.content),
                images.get(&render.shadow.image),
            ) {
                let (source, output) = (&content.texture_view, &image.texture_view);
                draw_blur(
                    &mut ctx, &pipelines, &blur, pipeline, prepared, source, output,
                );
            }
        }
    }

    let end = (phase.items.len(), Vec::new());
    let mut from = 0;
    for (to, glass) in breaks.iter().chain([&end]) {
        if from < *to {
            let mut pass = ctx.begin_tracked_render_pass(RenderPassDescriptor {
                label: Some("ui"),
                color_attachments: &[Some(target.get_unsampled_color_attachment())],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            if let Some(viewport) = camera.viewport.as_ref() {
                pass.set_camera_viewport(viewport);
            }
            if let Err(err) = phase.render_range(&mut pass, world, ui_view, from..*to) {
                error!("can't draw the UI: {err:?}");
            }
        }
        from = *to;
        let Some(pipeline) = pipelines.get_render_pipeline(blur.pipeline) else {
            continue;
        };
        for render in glass {
            let reflection = render.backdrop.reflection.as_ref().map(|(image, _)| image);
            let blurs = [
                (&render.prepared, Some(&render.backdrop.image)),
                (&render.prepared_reflection, reflection),
            ];
            for (prepared, image) in blurs {
                let image = image.and_then(|i| images.get(i));
                if let (Some(prepared), Some(image)) = (prepared, image) {
                    let (source, output) = (target.main_texture_view(), &image.texture_view);
                    draw_blur(
                        &mut ctx, &pipelines, &blur, pipeline, prepared, source, output,
                    );
                }
            }
        }
    }
}

fn draw_blur(
    ctx: &mut RenderContext,
    pipelines: &PipelineCache,
    blur: &BlurPipeline,
    pipeline: &RenderPipeline,
    prepared: &PreparedBlur,
    source: &TextureView,
    output: &TextureView,
) {
    let between = &prepared.between.default_view;
    let passes = [(source, between), (between, output)];
    for ((source, output), uniform) in passes.into_iter().zip(&prepared.uniforms) {
        let bind_group = ctx.render_device().create_bind_group(
            "byo_blur",
            &pipelines.get_bind_group_layout(&blur.layout),
            &BindGroupEntries::sequential((source, &blur.sampler, uniform.as_entire_binding())),
        );
        let mut pass = ctx.begin_tracked_render_pass(RenderPassDescriptor {
            label: Some("byo_blur"),
            color_attachments: &[Some(RenderPassColorAttachment {
                view: output,
                depth_slice: None,
                resolve_target: None,
                ops: Operations::default(),
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_render_pipeline(pipeline);
        pass.set_bind_group(0, &bind_group, &[]);
        pass.draw(0..3, 0..1);
    }
}
