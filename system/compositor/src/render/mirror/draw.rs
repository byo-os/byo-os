//! The render world's side of [`Mirror`]s: smaller pictures of what groups have drawn.

use bevy::prelude::*;
use bevy::render::Extract;
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_resource::*;
use bevy::render::renderer::{RenderContext, RenderDevice, RenderQueue, ViewQuery};
use bevy::render::sync_world::{MainEntity, MainEntityHashMap};
use bevy::render::texture::GpuImage;
use bevy::render::view::{ExtractedView, ViewTarget};

use super::{Cut, FORMAT, Mirror};
use crate::hdr::Limit;
use crate::render::backdrop::{LookParams, ReduceParams, ReducePipeline};
use crate::tree::Retired;

/// The pictures to make of what groups draw, by camera
#[derive(Resource, Default)]
pub struct Mirrors {
    by_camera: MainEntityHashMap<Vec<Picture>>,
    /// As in [`ReduceParams`]. These pictures can't have anything that is brighter than white.
    most: f32,
}

struct Picture {
    image: AssetId<Image>,
    cut: Cut,
    uniform: Option<Buffer>,
    pipeline: Option<CachedRenderPipelineId>,
}

pub fn extract(
    mut mirrors: ResMut<Mirrors>,
    viewers: Extract<Query<&Mirror, Without<Retired>>>,
    limit: Extract<Option<Res<Limit>>>,
) {
    let is_hdr = limit.as_ref().is_some_and(|limit| limit.0.is_some());
    mirrors.most = if is_hdr { 1.0 } else { 0.0 };
    mirrors.by_camera.clear();
    for mirror in &viewers {
        let Some(cut) = mirror.cut.clone() else {
            continue;
        };
        let pictures = mirrors
            .by_camera
            .entry(MainEntity::from(cut.camera))
            .or_default();
        pictures.push(Picture {
            image: mirror.image.id(),
            cut,
            uniform: None,
            pipeline: None,
        });
    }
}

pub(in crate::render) fn prepare(
    mut mirrors: ResMut<Mirrors>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    cache: Res<PipelineCache>,
    reduce: Res<ReducePipeline>,
    mut pipelines: ResMut<SpecializedRenderPipelines<ReducePipeline>>,
) {
    let most = mirrors.most;
    for picture in mirrors.by_camera.values_mut().flatten() {
        let mut buffer = UniformBuffer::from(ReduceParams {
            offset: picture.cut.fit.offset,
            ratio: picture.cut.fit.ratio,
            is_straight: 1.0,
            most,
            look: LookParams::default(),
        });
        buffer.write_buffer(&device, &queue);
        picture.uniform = buffer.buffer().cloned();
        picture.pipeline = Some(pipelines.specialize(&cache, &reduce, FORMAT));
    }
}

/// Make the pictures of what a camera has just drawn.
pub(in crate::render) fn draw(
    view: ViewQuery<(&ExtractedView, &ViewTarget)>,
    mirrors: Res<Mirrors>,
    images: Res<RenderAssets<GpuImage>>,
    reduce: Res<ReducePipeline>,
    pipelines: Res<PipelineCache>,
    mut ctx: RenderContext,
) {
    let (view, target) = view.into_inner();
    let Some(pictures) = mirrors
        .by_camera
        .get(&view.retained_view_entity.main_entity)
    else {
        return;
    };
    for picture in pictures {
        let pipeline = picture.pipeline;
        let pipeline = pipeline.and_then(|id| pipelines.get_render_pipeline(id));
        let (Some(pipeline), Some(image), Some(uniform)) =
            (pipeline, images.get(picture.image), &picture.uniform)
        else {
            continue;
        };
        let bind_group = ctx.render_device().create_bind_group(
            "byo_mirror",
            &pipelines.get_bind_group_layout(&reduce.layout),
            &BindGroupEntries::sequential((
                target.main_texture_view(),
                uniform.as_entire_binding(),
            )),
        );
        let mut pass = ctx.begin_tracked_render_pass(RenderPassDescriptor {
            label: Some("byo_mirror"),
            color_attachments: &[Some(RenderPassColorAttachment {
                view: &image.texture_view,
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
        let size = UVec2::new(image.texture.width(), image.texture.height());
        for part in &picture.cut.parts {
            let part = part.intersect(URect::from_corners(UVec2::ZERO, size));
            if !part.is_empty() {
                pass.set_scissor_rect(part.min.x, part.min.y, part.width(), part.height());
                pass.draw(0..3, 0..1);
            }
        }
    }
}
