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
use std::sync::Mutex;

use bevy::asset::{embedded_asset, load_embedded_asset};
use bevy::camera::NormalizedRenderTarget;
use bevy::core_pipeline::FullscreenShader;
use bevy::core_pipeline::{Core2d, Core2dSystems, Core3d, Core3dSystems, upscaling::upscaling};
use bevy::ecs::schedule::ScheduleCleanupPolicy;
use bevy::prelude::*;
use bevy::render::camera::ExtractedCamera;
use bevy::render::diagnostic::RecordDiagnostics;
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
use super::detail::{Drawing, Raster};
use super::edges::EdgesMaterial;
use super::group::{Backdrop, GroupMaterial, ShadowBlur, blur_step};
use super::keep::{Changed, Damage};
use super::matter::MatterMaterial;
use super::mirror::draw::{self as mirror, Mirrors};
use super::relief::ReliefMaterial;
use super::splash::SplashMaterial;
use super::turn::{self, TurnPipeline};
use crate::access::look::MOST_SPARED;
use crate::screens::{Shows, ShowsPart};
use crate::software::gpu::{Shown, upload};

pub struct GroupPlugin;

impl Plugin for GroupPlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "group.wesl");
        embedded_asset!(app, "blur.wgsl");
        embedded_asset!(app, "reduce.wgsl");
        embedded_asset!(app, "turn.wgsl");
        embedded_asset!(app, "relief.wgsl");
        embedded_asset!(app, "edges.wgsl");
        embedded_asset!(app, "matter.wgsl");
        embedded_asset!(app, "splash.wgsl");
        app.add_plugins((
            UiMaterialPlugin::<GroupMaterial>::default(),
            UiMaterialPlugin::<ReliefMaterial>::default(),
            UiMaterialPlugin::<EdgesMaterial>::default(),
            UiMaterialPlugin::<MatterMaterial>::default(),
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
            .init_resource::<Picture>()
            .init_resource::<Painted>()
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
                    (
                        prepare_blurs,
                        prepare_reductions.after(upload),
                        mirror::prepare,
                    )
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
    pub look: LookParams,
}

/// Other colors, the same as in `reduce.wgsl` and `turn.wgsl`.
#[derive(ShaderType, Clone, Copy, Debug, Default, PartialEq)]
pub(in crate::render) struct LookParams {
    /// Whether there are any, whether pixels flow into each other, and how many areas are spared
    what: Vec4,
    all: [Vec4; 3],
    spared_are: [Vec4; 3],
    /// In pixels of the picture
    spared: [Vec4; MOST_SPARED],
}

impl LookParams {
    pub fn new(part: &ShowsPart) -> Self {
        let is_smooth = part.is_smooth && part.ratio < 1.0;
        let what = Vec4::new(0.0, f32::from(is_smooth), 0.0, 0.0);
        let Some(colors) = &part.colors else {
            return Self { what, ..default() };
        };
        let mut spared = [Vec4::ZERO; MOST_SPARED];
        for (to, r) in spared.iter_mut().zip(&colors.spared) {
            *to = Vec4::new(r.min.x, r.min.y, r.max.x, r.max.y);
        }
        let count = colors.spared.len().min(MOST_SPARED);
        Self {
            what: Vec4::new(1.0, what.y, count as f32, 0.0),
            all: colors.all.0.map(Vec4::from),
            spared_are: colors.spared_are.0.map(Vec4::from),
            spared,
        }
    }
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

enum Source {
    /// What the camera itself has drawn
    Own,
    Image(AssetId<Image>),
    /// What was drawn without the GPU
    Page(TextureView),
}

struct Reduction {
    pipeline: CachedRenderPipelineId,
    source: Source,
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
    views: Query<(&ExtractedView, &ViewTarget, &ExtractedCamera)>,
    pages: Option<Res<Shown>>,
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
    for (view, target, info) in &views {
        let camera = view.retained_view_entity.main_entity;
        let Some(format) = target.out_texture_view_format() else {
            continue;
        };
        let uniform = |offset: Vec2, ratio: f32, most: f32, look: LookParams| {
            let mut buffer = UniformBuffer::from(ReduceParams {
                offset,
                ratio,
                is_straight: 0.0,
                most,
                look,
            });
            buffer.write_buffer(&device, &queue);
            buffer.buffer().expect("just written").clone()
        };
        let reduction = drawings.0.get(&camera).and_then(Drawing::reduction);
        let page = match &info.target {
            Some(NormalizedRenderTarget::Window(window)) => {
                pages.as_ref().and_then(|p| p.get(window.entity()))
            }
            _ => None,
        };
        let (source, parts) = match (presents.0.get(&camera), reduction) {
            _ if let Some(page) = page => {
                let whole = (None, uniform(Vec2::ZERO, 1.0, 0.0, default()), None);
                (Source::Page(page.clone()), vec![whole])
            }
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
                    (
                        Some(p.at),
                        uniform(offset, p.ratio, p.most, LookParams::new(p)),
                        None,
                    )
                };
                let parts = shows.parts.iter().map(&mut part).collect();
                (Source::Image(shows.image.id()), parts)
            }
            (None, Some((offset, ratio))) => (
                Source::Own,
                vec![(None, uniform(offset, ratio, 0.0, default()), None)],
            ),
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
    let source = match &reduction.source {
        Source::Own => target.main_texture_view(),
        Source::Page(page) => page,
        Source::Image(image) => match images.get(*image) {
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
    let recorder = ctx.diagnostic_recorder();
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
    let diagnostics = recorder.as_deref();
    let span = diagnostics.pass_span(&mut pass, "reduce");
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
    span.end(&mut pass);
}

/// The picture of the main camera, as it was in the last frame. Only what has changed is drawn into it.
#[derive(Resource, Default)]
struct Picture(Mutex<Option<OldPicture>>);

/// What was really drawn of the main camera's picture, for those who copy it
#[derive(Resource, Default)]
pub struct Painted(Mutex<(u64, Option<Vec<URect>>)>);

impl Painted {
    /// In pixels of the picture, in the frame of [`Changed::frame`]. `None` if it is everything, or nobody knows.
    pub fn parts(&self, frame: u64) -> Option<Vec<URect>> {
        let painted = self.0.lock().ok()?;
        painted.1.clone().filter(|_| painted.0 == frame)
    }
}

struct OldPicture {
    texture: Texture,
    view: TextureView,
    /// See [`Changed::frame`]
    frame: u64,
}

impl OldPicture {
    fn new(device: &RenderDevice, like: &Texture) -> Self {
        let texture = device.create_texture(&TextureDescriptor {
            label: Some("byo_picture"),
            size: like.size(),
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: like.format(),
            usage: TextureUsages::RENDER_ATTACHMENT
                | TextureUsages::TEXTURE_BINDING
                | TextureUsages::COPY_SRC
                | TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = texture.create_view(&default());
        Self {
            texture,
            view,
            frame: 0,
        }
    }

    fn is_like(&self, other: &Texture) -> bool {
        self.texture.size() == other.size() && self.texture.format() == other.format()
    }
}

fn copy(ctx: &mut RenderContext, from: &Texture, to: &Texture, part: URect) {
    let of = |texture| TexelCopyTextureInfo {
        texture,
        mip_level: 0,
        origin: Origin3d {
            x: part.min.x,
            y: part.min.y,
            z: 0,
        },
        aspect: TextureAspect::All,
    };
    let size = Extent3d {
        width: part.width(),
        height: part.height(),
        depth_or_array_layers: 1,
    };
    (ctx.command_encoder()).copy_texture_to_texture(of(from), of(to), size);
}

/// What of the picture to draw, in its pixels. `None` if all of it has to be.
fn damaged(damage: &Damage, drawn: &Raster, size: UVec2) -> Vec<URect> {
    let all = Rect::from_corners(Vec2::ZERO, size.as_vec2());
    let rects = damage.rects.iter().filter_map(|rect| {
        let rect = drawn.local(*rect).intersect(all);
        let rect = Rect::from_corners(rect.min.floor(), rect.max.ceil());
        (!rect.is_empty()).then(|| rect.as_urect())
    });
    rects.collect()
}

/// Draw the UI of a camera, and capture what is behind glass on the way. Of the main camera's picture, only what isn't
/// as it was in the last frame is drawn.
#[allow(clippy::too_many_arguments)]
fn ui_pass(
    world: &World,
    view: ViewQuery<&UiCameraView>,
    ui_views: Query<(&ExtractedView, &UiViewTarget)>,
    targets: Query<(&ViewTarget, &ExtractedCamera, &Msaa)>,
    phases: Res<ViewSortedRenderPhases<TransparentUi>>,
    (backdrops, shadows, drawings): (Res<Backdrops>, Res<Shadows>, Res<Drawings>),
    (picture, painted, changed): (Res<Picture>, Res<Painted>, Res<Changed>),
    images: Res<RenderAssets<GpuImage>>,
    blur: Res<BlurPipeline>,
    pipelines: Res<PipelineCache>,
    mut ctx: RenderContext,
) {
    let ui_view = view.into_inner().0;
    let Ok((view, target)) = ui_views.get(ui_view) else {
        return;
    };
    let Ok((target, camera, msaa)) = targets.get(target.0) else {
        return;
    };
    let Some(phase) = phases.get(&view.retained_view_entity) else {
        return;
    };
    if phase.items.is_empty() {
        return;
    }

    let main_texture = target.main_texture();
    let size = UVec2::new(main_texture.width(), main_texture.height());
    let all = URect::from_corners(UVec2::ZERO, size);
    let this_camera = view.retained_view_entity.main_entity;
    let is_main = changed.main == Some(this_camera);
    // With planes in space, everything can have changed, and the picture isn't in one texture.
    let mut picture = (picture.0.lock().ok()).filter(|_| is_main && *msaa == Msaa::Off);
    let mut damage = None;
    if let Some(picture) = picture.as_deref_mut() {
        if !picture.as_ref().is_some_and(|p| p.is_like(main_texture)) {
            *picture = Some(OldPicture::new(ctx.render_device(), main_texture));
        }
        let is_last = picture
            .as_ref()
            .is_some_and(|p| p.frame + 1 == changed.frame);
        damage = changed.damage.as_ref().filter(|_| is_last);
    }
    let old = picture.as_deref().and_then(Option::as_ref);
    let old = old.filter(|_| damage.is_some());
    let drawn = drawings.0.get(&this_camera).copied().unwrap_or_default();
    let parts = damage.map(|damage| damaged(damage, &drawn.drawn, size));
    if is_main && let Ok(mut painted) = painted.0.lock() {
        *painted = (changed.frame, parts.clone());
    }
    if let (Some(old), Some(parts)) = (old, &parts) {
        // What is behind everything
        for part in parts {
            copy(&mut ctx, main_texture, &old.texture, *part);
        }
    }
    // What is new: an image of glass or of a shadow
    let is_new = |id| damage.is_none_or(|d| d.captures.contains(&id));

    // Where the pass is interrupted, and the glass that needs it.
    let mut breaks: Vec<(usize, Vec<&BackdropRender>)> = Vec::new();
    let mut level = None;
    if !backdrops.glass.is_empty() {
        for (index, item) in phase.items.values().enumerate() {
            let Some(render) = backdrops.glass.get(&item.entity.1) else {
                continue;
            };
            // Always at the same place, whether only some or all of a level is new
            if level.replace(render.backdrop.level) != Some(render.backdrop.level) {
                breaks.push((index, Vec::new()));
            }
            if render.backdrop.images().any(|i| is_new(i.0.id())) {
                breaks.last_mut().expect("there is one").1.push(render);
            }
        }
        breaks.retain(|(_, glass)| !glass.is_empty());
    }

    if let Some(pipeline) = pipelines.get_render_pipeline(blur.pipeline) {
        let shadows = shadows.0.iter().filter(|s| s.target == this_camera);
        for render in shadows.filter(|s| is_new(s.shadow.image.id())) {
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

    let recorder = ctx.diagnostic_recorder();
    let diagnostics = recorder.as_deref();
    let name = if is_main { "main" } else { "group" };
    let end = (phase.items.len(), Vec::new());
    let mut from = 0;
    for (to, glass) in breaks.iter().chain([&end]) {
        if from < *to && parts.as_ref().is_none_or(|parts| !parts.is_empty()) {
            let attachment = match old {
                Some(old) => RenderPassColorAttachment {
                    view: &old.view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: Operations {
                        load: LoadOp::Load,
                        store: StoreOp::Store,
                    },
                },
                None => target.get_unsampled_color_attachment(),
            };
            let mut pass = ctx.begin_tracked_render_pass(RenderPassDescriptor {
                label: Some("ui"),
                color_attachments: &[Some(attachment)],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            let span = diagnostics.pass_span(&mut pass, name);
            if let Some(viewport) = camera.viewport.as_ref() {
                pass.set_camera_viewport(viewport);
            }
            for part in parts.as_deref().unwrap_or(&[all]) {
                if parts.is_some() {
                    pass.set_scissor_rect(part.min.x, part.min.y, part.width(), part.height());
                }
                if let Err(err) = phase.render_range(&mut pass, world, ui_view, from..*to) {
                    error!("can't draw the UI: {err:?}");
                }
            }
            span.end(&mut pass);
        }
        from = *to;
        let Some(pipeline) = pipelines.get_render_pipeline(blur.pipeline) else {
            continue;
        };
        let mut drawn = HashSet::new();
        let captures = glass.iter().map(|g| &g.backdrop);
        for (image, ..) in captures.flat_map(|b| b.images()) {
            if !is_new(image.id()) || !drawn.insert(image.id()) {
                continue;
            }
            if let (Some(prepared), Some(image)) =
                (backdrops.blurs.get(&image.id()), images.get(image))
            {
                let source = old.map_or(target.main_texture_view(), |old| &old.view);
                let output = &image.texture_view;
                draw_blur(
                    &mut ctx, &pipelines, &blur, pipeline, prepared, source, output,
                );
            }
        }
    }

    if let Some(Some(picture)) = picture.as_deref_mut() {
        match parts.is_some() {
            true => copy(&mut ctx, &picture.texture, main_texture, all),
            false => copy(&mut ctx, main_texture, &picture.texture, all),
        }
        picture.frame = changed.frame;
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
    let diagnostics = ctx.diagnostic_recorder();
    let diagnostics = diagnostics.as_deref();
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
        let span = diagnostics.pass_span(&mut pass, "blur");
        pass.set_render_pipeline(pipeline);
        pass.set_bind_group(0, &bind_group, &[]);
        pass.draw(0..3, 0..1);
        span.end(&mut pass);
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
