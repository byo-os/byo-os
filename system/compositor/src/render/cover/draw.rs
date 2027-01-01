//! The render world's side of the [`Cover`]: the picture, and how it is drawn.

use std::time::Instant;

use bevy::asset::{embedded_asset, load_embedded_asset};
use bevy::core_pipeline::FullscreenShader;
use bevy::prelude::*;
use bevy::render::render_resource::binding_types::{texture_2d, uniform_buffer};
use bevy::render::render_resource::*;
use bevy::render::renderer::{RenderContext, RenderDevice, RenderQueue, ViewQuery};
use bevy::render::view::{ExtractedView, ViewTarget};
use bevy::render::{Extract, ExtractSchedule, Render, RenderApp, RenderStartup, RenderSystems};

use super::{Cover, Params};
use crate::screens::MainCamera;

pub(super) fn build(app: &mut App) {
    embedded_asset!(app, "../cover.wgsl");
    let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
        return;
    };
    render_app
        .init_resource::<Shown>()
        .init_resource::<Kept>()
        .add_systems(RenderStartup, init_pipeline)
        .add_systems(ExtractSchedule, extract)
        // `backdrop.rs` says when it is drawn.
        .add_systems(Render, prepare.in_set(RenderSystems::PrepareResources));
}

/// What is drawn on top of the camera with this entity
#[derive(Clone, Copy)]
struct Extracted {
    camera: Entity,
    number: u64,
    params: Params,
    before: Option<Params>,
}

#[derive(Resource, Default)]
pub(in crate::render) struct Shown(Option<Extracted>);

/// The picture, and what it takes to draw it
#[derive(Resource, Default)]
pub(in crate::render) struct Kept {
    picture: Option<(u64, Texture)>,
    now: Option<Buffer>,
    before: Option<Buffer>,
    pipeline: Option<CachedRenderPipelineId>,
}

fn extract(
    mut shown: ResMut<Shown>,
    cover: Extract<Option<Res<Cover>>>,
    cameras: Extract<Query<Entity, With<MainCamera>>>,
) {
    shown.0 = cover.as_ref().and_then(|cover| {
        Some(Extracted {
            camera: cameras.single().ok()?,
            number: cover.number,
            params: cover.params(Instant::now())?,
            before: cover.before,
        })
    });
}

#[derive(Resource)]
pub(in crate::render) struct CoverPipeline {
    layout: BindGroupLayoutDescriptor,
    shader: Handle<Shader>,
    vertex: VertexState,
}

fn init_pipeline(
    mut commands: Commands,
    fullscreen: Res<FullscreenShader>,
    assets: Res<AssetServer>,
) {
    let layout = BindGroupLayoutDescriptor::new(
        "byo_cover",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::FRAGMENT,
            (
                texture_2d(TextureSampleType::Float { filterable: true }),
                uniform_buffer::<Params>(false),
            ),
        ),
    );
    commands.insert_resource(CoverPipeline {
        layout,
        shader: load_embedded_asset!(assets.as_ref(), "../cover.wgsl"),
        vertex: fullscreen.to_vertex_state(),
    });
    commands.init_resource::<SpecializedRenderPipelines<CoverPipeline>>();
}

impl SpecializedRenderPipeline for CoverPipeline {
    type Key = TextureFormat;

    fn specialize(&self, format: TextureFormat) -> RenderPipelineDescriptor {
        RenderPipelineDescriptor {
            label: Some("byo_cover".into()),
            layout: vec![self.layout.clone()],
            vertex: self.vertex.clone(),
            fragment: Some(FragmentState {
                shader: self.shader.clone(),
                targets: vec![Some(ColorTargetState {
                    format,
                    blend: Some(BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: ColorWrites::ALL,
                })],
                ..default()
            }),
            ..default()
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn prepare(
    shown: Res<Shown>,
    mut kept: ResMut<Kept>,
    views: Query<(&ExtractedView, &ViewTarget)>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    cache: Res<PipelineCache>,
    pipeline: Res<CoverPipeline>,
    mut pipelines: ResMut<SpecializedRenderPipelines<CoverPipeline>>,
) {
    // It is there before it is needed, as the first picture would have to wait for it otherwise. With HDR, it is another.
    let is_shown = |view: &ExtractedView| {
        let camera = view.retained_view_entity.main_entity.id();
        shown.0.as_ref().is_some_and(|shown| shown.camera == camera)
    };
    let target = match kept.pipeline {
        None => views.iter().next(),
        Some(_) => views.iter().find(|(view, _)| is_shown(view)),
    };
    if let Some((_, target)) = target {
        let format = target.main_texture_format();
        kept.pipeline = Some(pipelines.specialize(&cache, &pipeline, format));
    }
    let Some(shown) = &shown.0 else {
        (kept.picture, kept.now, kept.before) = default();
        return;
    };
    let uniform = |params: Params| {
        let mut buffer = UniformBuffer::from(params);
        buffer.write_buffer(&device, &queue);
        buffer.buffer().cloned()
    };
    kept.now = uniform(shown.params);
    kept.before = shown.before.and_then(uniform);
}

/// Keep what is drawn if that is a new picture, or draw the one that there is.
pub(in crate::render) fn draw(
    view: ViewQuery<(&ExtractedView, &ViewTarget)>,
    shown: Res<Shown>,
    mut kept: ResMut<Kept>,
    cover: Res<CoverPipeline>,
    pipelines: Res<PipelineCache>,
    mut ctx: RenderContext,
) {
    let (view, target) = view.into_inner();
    let Some(shown) = &shown.0 else {
        return;
    };
    if view.retained_view_entity.main_entity.id() != shown.camera {
        return;
    }
    let drawn = target.main_texture();
    let is_new = kept.picture.as_ref().is_none_or(|p| p.0 != shown.number);
    let uniform = if is_new { &kept.before } else { &kept.now };
    let pipeline = kept.pipeline;
    let pipeline = pipeline.and_then(|id| pipelines.get_render_pipeline(id));
    if let (Some((_, picture)), Some(uniform), Some(pipeline)) = (&kept.picture, uniform, pipeline)
        && picture.size() == drawn.size()
    {
        let bind_group = ctx.render_device().create_bind_group(
            "byo_cover",
            &pipelines.get_bind_group_layout(&cover.layout),
            &BindGroupEntries::sequential((
                &picture.create_view(&TextureViewDescriptor::default()),
                uniform.as_entire_binding(),
            )),
        );
        let mut pass = ctx.begin_tracked_render_pass(RenderPassDescriptor {
            label: Some("byo_cover"),
            color_attachments: &[Some(RenderPassColorAttachment {
                view: target.main_texture_view(),
                depth_slice: None,
                resolve_target: None,
                ops: Operations {
                    load: LoadOp::Load,
                    store: StoreOp::Store,
                },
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
    if !is_new {
        return;
    }
    let texture = ctx.render_device().create_texture(&TextureDescriptor {
        label: Some("byo_cover"),
        size: drawn.size(),
        mip_level_count: 1,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format: drawn.format(),
        usage: TextureUsages::COPY_DST | TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    ctx.command_encoder().copy_texture_to_texture(
        drawn.as_image_copy(),
        texture.as_image_copy(),
        drawn.size(),
    );
    kept.picture = Some((shown.number, texture));
}
