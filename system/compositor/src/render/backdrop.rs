//! The render world's side of [groups](super::group): rendering each at its place,
//! and capturing what is behind glass.
//!
//! Bevy draws all UI of a camera in one render pass, in which nothing can look at
//! what is drawn already. [`ui_pass`] replaces that. It interrupts the pass where
//! the first glass of a level comes, blurs what is there into the textures of all
//! glass of that level, and goes on. UI without glass is drawn as before.
//!
//! Shadows of groups are blurred the same way, but from what is in the group, before the pass.
//!
//! The cameras of groups that are scaled down draw more pixels than their texture has, see
//! [`super::detail`]. [`reduce`] makes the average of them. The main camera can do the same for all
//! of the display, see [`crate::scale`]. With several screens, it is how each window gets its part of
//! what the main camera has drawn for all of them, see [`crate::screens`].

use std::collections::{HashMap, HashSet};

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

use super::cover;
use super::detail::Drawing;
use super::edges::EdgesMaterial;
use super::group::{Backdrop, GroupMaterial, ShadowBlur, blur_step};
use super::mirror::{self, Mirrors};
use super::relief::ReliefMaterial;
use super::splash::SplashMaterial;
use super::turn::{self, TurnPipeline};
use crate::screens::{Shows, ShowsPart};

pub struct GroupPlugin;

impl Plugin for GroupPlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "group.wesl");
        embedded_asset!(app, "blur.wgsl");
        embedded_asset!(app, "reduce.wgsl");
        embedded_asset!(app, "turn.wgsl");
        embedded_asset!(app, "relief.wgsl");
        embedded_asset!(app, "edges.wgsl");
        embedded_asset!(app, "splash.wgsl");
        app.add_plugins((
            UiMaterialPlugin::<GroupMaterial>::default(),
            UiMaterialPlugin::<ReliefMaterial>::default(),
            UiMaterialPlugin::<EdgesMaterial>::default(),
            UiMaterialPlugin::<SplashMaterial>::default(),
        ));

        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        render_app
            .init_resource::<Drawings>()
            .init_resource::<Presents>()
            .init_resource::<Reductions>()
            .init_resource::<Mirrors>()
            .init_resource::<SpecializedRenderPipelines<ReducePipeline>>()
            .init_resource::<SpecializedRenderPipelines<TurnPipeline>>()
            .init_resource::<Backdrops>()
            .init_resource::<Shadows>()
            .add_systems(
                RenderStartup,
                (
                    init_blur_pipeline,
                    init_reduce_pipeline,
                    turn::init_pipeline,
                ),
            )
            .add_systems(
                ExtractSchedule,
                (
                    extract_drawings,
                    extract_presents,
                    extract_backdrops,
                    extract_shadows,
                    mirror::extract,
                ),
            )
            .add_systems(
                Render,
                (
                    move_group_views.in_set(RenderSystems::CreateViews),
                    (prepare_blurs, prepare_reductions, mirror::prepare)
                        .in_set(RenderSystems::PrepareResources),
                ),
            )
            .add_systems(
                Core2d,
                (
                    ui_pass.after(Core2dSystems::PostProcess).before(upscaling),
                    reduce.after(upscaling),
                    mirror::draw.after(reduce),
                ),
            )
            .add_systems(
                Core3d,
                (
                    ui_pass.after(Core3dSystems::PostProcess).before(upscaling),
                    cover::draw.after(ui_pass).before(upscaling),
                    reduce.after(upscaling),
                    mirror::draw.after(reduce),
                ),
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

/// What groups draw, by camera.
#[derive(Resource, Default)]
struct Drawings(MainEntityHashMap<Drawing>);

fn extract_drawings(mut drawings: ResMut<Drawings>, cameras: Extract<Query<(Entity, &Drawing)>>) {
    drawings.0.clear();
    let cameras = cameras.iter().map(|(e, d)| (MainEntity::from(e), *d));
    drawings.0.extend(cameras);
}

/// What of the picture of all screens windows show, by camera.
#[derive(Resource, Default)]
struct Presents(MainEntityHashMap<Shows>);

fn extract_presents(mut presents: ResMut<Presents>, cameras: Extract<Query<(Entity, &Shows)>>) {
    presents.0.clear();
    let cameras = cameras.iter();
    presents
        .0
        .extend(cameras.map(|(e, s)| (MainEntity::from(e), s.clone())));
}

/// Bevy's UI cameras always show what is at the top left of the window, with its pixels.
fn move_group_views(
    drawings: Res<Drawings>,
    mut views: Query<&mut ExtractedView, With<UiViewTarget>>,
) {
    for mut view in &mut views {
        let Some(drawing) = drawings.0.get(&view.retained_view_entity.main_entity) else {
            continue;
        };
        let drawn = drawing.drawn;
        let at = view.world_from_view.translation() + drawn.min.extend(0.0);
        let pixel = 1.0 / drawn.density;
        let transform = Transform::from_translation(at).with_scale(Vec3::new(pixel, pixel, 1.0));
        view.world_from_view = transform.into();
    }
}

/// What has to be captured.
#[derive(Resource, Default)]
struct Backdrops {
    /// By stand-in
    glass: MainEntityHashMap<BackdropRender>,
    /// By what they are drawn into, which glass can share
    blurs: HashMap<AssetId<Image>, PreparedBlur>,
}

struct BackdropRender {
    backdrop: Backdrop,
    /// The camera that draws what is behind.
    target: MainEntity,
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
    /// Uniforms of each pass
    uniforms: Vec<Buffer>,
    /// What each but the last one draws into
    between: Vec<CachedTexture>,
}

/// One of the passes that a blur is made of
#[derive(Debug, Clone, Copy, PartialEq)]
struct Pass {
    /// Position and size of what to look at, in pixels of the source
    region: Rect,
    /// How many pixels it draws
    size: Vec2,
    direction: Vec2,
    /// As in [`BlurParams`]
    sigma: f32,
}

/// The passes that blur a part of a picture. A coarse one has fewer pixels before it begins, so that it only
/// has to look at a small part of them.
fn passes(region: Rect, blur: f32, is_coarse: bool) -> Vec<Pass> {
    let step = blur_step(blur);
    let pass = |region, size, direction, sigma| Pass {
        region,
        size,
        direction,
        sigma,
    };
    if is_coarse && step > 1.0 {
        let size = region.size() / step;
        let small = Rect::from_corners(Vec2::ZERO, size);
        return vec![
            pass(region, size, Vec2::ZERO, -step),
            pass(small, size, Vec2::X, blur / step),
            pass(small, size, Vec2::Y, blur / step),
        ];
    }
    // Only the first pass reduces the width, and only the second the height.
    let between = Vec2::new(region.width() / step, region.height());
    let half = Rect::from_corners(Vec2::ZERO, between);
    vec![
        pass(region, between, Vec2::X, blur),
        pass(half, region.size() / step, Vec2::Y, blur),
    ]
}

fn extract_backdrops(
    mut backdrops: ResMut<Backdrops>,
    stand_ins: Extract<Query<(Entity, &Backdrop, &ComputedUiTargetCamera)>>,
) {
    backdrops.blurs.clear();
    backdrops.glass.clear();
    backdrops
        .glass
        .extend(stand_ins.iter().filter_map(|(entity, backdrop, target)| {
            let render = BackdropRender {
                backdrop: backdrop.clone(),
                target: target.get()?.into(),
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
    /// Standard deviation in pixels of the source. If it is negative, there is no blur, but each pixel is the
    /// average of as many in each direction.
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
    drawings: Res<Drawings>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    mut textures: ResMut<TextureCache>,
) {
    let mut prepare = |region: Rect, blur: f32, is_alone: bool, is_coarse: bool| {
        let passes = passes(region, blur, is_coarse);
        let uniform = |pass: &Pass| {
            let (at, size) = (pass.region.min, pass.region.size());
            let mut buffer = UniformBuffer::from(BlurParams {
                region: at.extend(size.x).extend(size.y),
                direction: pass.direction,
                sigma: pass.sigma,
                is_alone: is_alone.into(),
            });
            buffer.write_buffer(&device, &queue);
            buffer.buffer().expect("just written").clone()
        };
        let mut texture = |pass: &Pass| {
            let size = pass.size.round().as_uvec2().max(UVec2::ONE);
            textures.get(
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
            )
        };
        PreparedBlur {
            uniforms: passes.iter().map(uniform).collect(),
            // The last one draws into the image itself.
            between: passes[..passes.len() - 1]
                .iter()
                .map(&mut texture)
                .collect(),
        }
    };
    let Backdrops { glass, blurs } = &mut *backdrops;
    for render in glass.values() {
        let region = render.backdrop.region;
        // The texture of what is behind begins at its own place, and may have more pixels.
        let drawing = drawings.0.get(&render.target).copied().unwrap_or_default();
        let region = drawing.drawn.local(region);
        for (image, blur, is_coarse) in render.backdrop.images() {
            let blur = || prepare(region, blur * drawing.drawn.density, false, is_coarse);
            blurs.entry(image.id()).or_insert_with(blur);
        }
    }
    for render in &mut shadows.0 {
        render.prepared = Some(prepare(
            render.shadow.region,
            render.shadow.blur,
            true,
            false,
        ));
    }
}

/// The same as in `reduce.wgsl`.
#[derive(ShaderType)]
pub(super) struct ReduceParams {
    /// Where the first pixel of the result begins, in pixels of the source.
    pub offset: Vec2,
    /// How many of them become one in each direction.
    pub ratio: f32,
    /// 1 if colors shouldn't be multiplied by alpha, as in images.
    pub is_straight: f32,
    /// How bright a pixel can be, as a multiple of white. 0 if there is nothing to do.
    pub most: f32,
}

#[derive(Resource)]
pub(super) struct ReducePipeline {
    pub layout: BindGroupLayoutDescriptor,
    shader: Handle<Shader>,
    vertex: VertexState,
}

impl SpecializedRenderPipeline for ReducePipeline {
    /// That of the group's texture, which layers can choose
    type Key = TextureFormat;

    fn specialize(&self, format: TextureFormat) -> RenderPipelineDescriptor {
        RenderPipelineDescriptor {
            label: Some("byo_reduce".into()),
            layout: vec![self.layout.clone()],
            vertex: self.vertex.clone(),
            fragment: Some(FragmentState {
                shader: self.shader.clone(),
                targets: vec![Some(ColorTargetState {
                    format,
                    blend: None,
                    write_mask: ColorWrites::ALL,
                })],
                ..default()
            }),
            ..default()
        }
    }
}

fn init_reduce_pipeline(
    mut commands: Commands,
    fullscreen: Res<FullscreenShader>,
    assets: Res<AssetServer>,
) {
    let layout = BindGroupLayoutDescriptor::new(
        "byo_reduce",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::FRAGMENT,
            (
                texture_2d(TextureSampleType::Float { filterable: true }),
                uniform_buffer::<ReduceParams>(false),
            ),
        ),
    );
    commands.insert_resource(ReducePipeline {
        layout,
        shader: load_embedded_asset!(assets.as_ref(), "reduce.wgsl"),
        vertex: fullscreen.to_vertex_state(),
    });
}

/// How to reduce what groups or the main camera have drawn, by camera.
#[derive(Resource, Default)]
struct Reductions(MainEntityHashMap<Reduction>);

struct Reduction {
    pipeline: CachedRenderPipelineId,
    /// Not what the camera itself has drawn
    source: Option<AssetId<Image>>,
    /// Where to draw, if that isn't everywhere, and how
    parts: Vec<(Option<URect>, Buffer, Option<Turning>)>,
}

/// A part that is turned
#[derive(Clone, Copy)]
struct Turning {
    pipeline: CachedRenderPipelineId,
    /// What it looked like before, if one still sees that
    old: Option<AssetId<Image>>,
}

#[allow(clippy::too_many_arguments)]
fn prepare_reductions(
    mut reductions: ResMut<Reductions>,
    (drawings, presents): (Res<Drawings>, Res<Presents>),
    views: Query<(&ExtractedView, &ViewTarget)>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    cache: Res<PipelineCache>,
    (pipeline, turn): (Res<ReducePipeline>, Res<TurnPipeline>),
    (mut pipelines, mut turn_pipelines): (
        ResMut<SpecializedRenderPipelines<ReducePipeline>>,
        ResMut<SpecializedRenderPipelines<TurnPipeline>>,
    ),
) {
    reductions.0.clear();
    for (view, target) in &views {
        let camera = view.retained_view_entity.main_entity;
        let Some(format) = target.out_texture_view_format() else {
            continue;
        };
        let uniform = |offset: Vec2, ratio: f32, most: f32| {
            let mut buffer = UniformBuffer::from(ReduceParams {
                offset,
                ratio,
                is_straight: 0.0,
                most,
            });
            buffer.write_buffer(&device, &queue);
            buffer.buffer().expect("just written").clone()
        };
        let reduction = drawings.0.get(&camera).and_then(Drawing::reduction);
        let (source, parts) = match (presents.0.get(&camera), reduction) {
            (Some(shows), _) => {
                // The shader counts from the corner of the window.
                let mut part = |p: &ShowsPart| {
                    if let Some(turned) = &p.turned {
                        let turning = Turning {
                            pipeline: turn_pipelines.specialize(&cache, &turn, format),
                            old: turned.going.as_ref().map(|going| going.old.image.id()),
                        };
                        let uniform = turn::uniform(p, turned, &device, &queue);
                        return (Some(p.at), uniform, Some(turning));
                    }
                    let offset = p.offset - p.at.min.as_vec2() * p.ratio;
                    (Some(p.at), uniform(offset, p.ratio, p.most), None)
                };
                let parts = shows.parts.iter().map(&mut part).collect();
                (Some(shows.image.id()), parts)
            }
            (None, Some((offset, ratio))) => {
                (None, vec![(None, uniform(offset, ratio, 0.0), None)])
            }
            (None, None) => continue,
        };
        let reduction = Reduction {
            pipeline: pipelines.specialize(&cache, &pipeline, format),
            source,
            parts,
        };
        reductions.0.insert(camera, reduction);
    }
}

/// Make the average of what a group has drawn with more pixels than its texture has. Bevy has
/// put it there already, but only looks at a few of them.
fn reduce(
    view: ViewQuery<(&ExtractedView, &ViewTarget, &ExtractedCamera)>,
    images: Res<RenderAssets<GpuImage>>,
    reductions: Res<Reductions>,
    (reduce, turn): (Res<ReducePipeline>, Res<TurnPipeline>),
    pipelines: Res<PipelineCache>,
    mut ctx: RenderContext,
) {
    let (view, target, info) = view.into_inner();
    let camera = view.retained_view_entity.main_entity;
    let Some(reduction) = reductions.0.get(&camera) else {
        return;
    };
    let (Some(pipeline), Some(output)) = (
        pipelines.get_render_pipeline(reduction.pipeline),
        target.out_texture(),
    ) else {
        return;
    };
    let source = match reduction.source {
        None => target.main_texture_view(),
        Some(image) => match images.get(image) {
            Some(image) => &image.texture_view,
            None => return,
        },
    };
    let bind_group = |uniform: &Buffer| {
        ctx.render_device().create_bind_group(
            "byo_reduce",
            &pipelines.get_bind_group_layout(&reduce.layout),
            &BindGroupEntries::sequential((source, uniform.as_entire_binding())),
        )
    };
    let parts = reduction.parts.iter();
    let parts: Vec<_> = parts
        .filter_map(|(at, uniform, turning)| {
            let Some(turning) = turning else {
                return Some((*at, bind_group(uniform), pipeline));
            };
            let old = turning.old.and_then(|old| images.get(old));
            let old = old.map_or(source, |old| &old.texture_view);
            let layout = pipelines.get_bind_group_layout(&turn.layout);
            let device = ctx.render_device();
            let bind_group = turn.bind_group(device, &layout, source, old, uniform);
            let pipeline = pipelines.get_render_pipeline(turning.pipeline)?;
            Some((*at, bind_group, pipeline))
        })
        .collect();
    // The window may just have become smaller.
    let size = info.physical_target_size.unwrap_or_default();
    let mut pass = ctx.begin_tracked_render_pass(RenderPassDescriptor {
        label: Some("byo_reduce"),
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
    for (at, bind_group, pipeline) in &parts {
        if let Some(at) = at {
            let at = at.intersect(URect::from_corners(UVec2::ZERO, size));
            if at.is_empty() {
                continue;
            }
            pass.set_scissor_rect(at.min.x, at.min.y, at.width(), at.height());
        }
        pass.set_render_pipeline(pipeline);
        pass.set_bind_group(0, bind_group, &[]);
        pass.draw(0..3, 0..1);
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
    if !backdrops.glass.is_empty() {
        for (index, item) in phase.items.values().enumerate() {
            let Some(render) = backdrops.glass.get(&item.entity.1) else {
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
        let mut drawn = HashSet::new();
        let captures = glass.iter().map(|g| &g.backdrop);
        for (image, ..) in captures.flat_map(|b| b.images()) {
            if !drawn.insert(image.id()) {
                continue;
            }
            if let (Some(prepared), Some(image)) =
                (backdrops.blurs.get(&image.id()), images.get(image))
            {
                let (source, output) = (target.main_texture_view(), &image.texture_view);
                draw_blur(
                    &mut ctx, &pipelines, &blur, pipeline, prepared, source, output,
                );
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
    let between = || prepared.between.iter().map(|t| &t.default_view);
    let sources = std::iter::once(source).chain(between());
    let outputs = between().chain([output]);
    for ((source, output), uniform) in sources.zip(outputs).zip(&prepared.uniforms) {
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

#[cfg(test)]
mod tests {
    use super::*;

    /// How often each pixel of a pass looks at the source, as in `blur.wgsl`
    fn samples(pass: &Pass) -> f32 {
        let reach = pass.sigma * 2.5;
        match pass.sigma {
            s if s < 0.0 => (s / 2.0).powi(2),
            0.0 => 1.0,
            _ => 2.0 * (reach / (reach / 48.0).max(1.0)).ceil() + 1.0,
        }
    }

    fn work(passes: &[Pass]) -> f32 {
        let all = passes.iter();
        all.map(|p| samples(p) * p.size.element_product()).sum()
    }

    #[test]
    fn blurs_end_up_with_the_same_pixels() {
        let region = Rect::new(16.0, 32.0, 1616.0, 1232.0);
        for blur in [0.0, 2.0, 5.0, 12.0, 20.0, 64.0] {
            let size = region.size() / blur_step(blur);
            for is_coarse in [false, true] {
                let passes = passes(region, blur, is_coarse);
                assert_eq!(passes[0].region, region);
                assert_eq!(passes.last().unwrap().size, size, "{blur}");
                // Each looks at all that the one before it has drawn.
                for pair in passes.windows(2) {
                    let all = Rect::from_corners(Vec2::ZERO, pair[0].size);
                    assert_eq!(pair[1].region, all, "{blur}");
                }
            }
        }
    }

    /// Windows of glass have to be cheap: several can be on top of each other, and what is behind each is
    /// captured in every frame.
    #[test]
    fn glass_costs_little() {
        // A large window on a display with two pixels for each of ours, and a blur of 10
        let region = Rect::new(0.0, 0.0, 2400.0, 1600.0);
        let (usual, coarse) = (passes(region, 20.0, false), passes(region, 20.0, true));
        assert_eq!((usual.len(), coarse.len()), (2, 3));
        let pixels: f32 = coarse.iter().map(|p| p.size.element_product()).sum();
        assert_eq!(pixels, 3.0 * 300.0 * 200.0);
        assert!(work(&usual) > 15.0 * work(&coarse));
        // Less than looking at each pixel of the window once, also on other displays
        assert!(work(&coarse) < region.size().element_product());
        let region = Rect::new(0.0, 0.0, 1200.0, 800.0);
        assert!(work(&passes(region, 10.0, true)) < 3.0 * region.size().element_product());
    }
}
