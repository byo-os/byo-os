//! The render world's side of buffers: uploads, and the conversion to an image.

use bevy::asset::{embedded_asset, load_embedded_asset};
use bevy::core_pipeline::FullscreenShader;
use bevy::ecs::entity::EntityHashMap;
use bevy::prelude::*;
use bevy::render::render_asset::{RenderAssets, prepare_assets};
use bevy::render::render_resource::binding_types::{sampler, texture_2d, uniform_buffer};
use bevy::render::render_resource::*;
use bevy::render::renderer::{RenderDevice, RenderQueue};
use bevy::render::texture::GpuImage;
use bevy::render::{ExtractSchedule, MainWorld, Render, RenderApp, RenderStartup, RenderSystems};

use super::{BufferProps, Conversion, Conversions, format::Format};

pub struct BufferPlugin;

impl Plugin for BufferPlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "convert.wgsl");
        app.init_resource::<Conversions>();
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        render_app
            .init_resource::<Waiting>()
            .init_resource::<Buffers>()
            .add_systems(RenderStartup, init_pipeline)
            .add_systems(ExtractSchedule, extract)
            .add_systems(
                Render,
                convert
                    .in_set(RenderSystems::PrepareResources)
                    .after(prepare_assets::<GpuImage>),
            );
    }
}

/// Conversions that aren't done yet. The first ones have to wait for the shader.
#[derive(Resource, Default)]
struct Waiting(Vec<Conversion>);

/// The textures that memory is copied to, for each buffer.
#[derive(Resource, Default)]
struct Buffers(EntityHashMap<Source>);

struct Source {
    size: UVec2,
    format: Format,
    planes: Vec<(Texture, TextureView)>,
}

fn extract(
    mut world: ResMut<MainWorld>,
    mut waiting: ResMut<Waiting>,
    mut buffers: ResMut<Buffers>,
) {
    let mut new = std::mem::take(&mut world.resource_mut::<Conversions>().0);
    waiting.0.append(&mut new);
    let exists = |buffer: Entity| world.get::<BufferProps>(buffer).is_some();
    buffers.0.retain(|buffer, _| exists(*buffer));
    waiting.0.retain(|c| exists(c.buffer));
}

/// The same as in `convert.wgsl`.
#[derive(ShaderType)]
struct Params {
    colors: Mat4,
    model: u32,
    swap: u32,
    padding: UVec2,
}

#[derive(Resource)]
struct ConvertPipeline {
    layout: BindGroupLayoutDescriptor,
    sampler: Sampler,
    pipeline: CachedRenderPipelineId,
}

fn init_pipeline(
    mut commands: Commands,
    device: Res<RenderDevice>,
    cache: Res<PipelineCache>,
    fullscreen: Res<FullscreenShader>,
    assets: Res<AssetServer>,
) {
    let plane = texture_2d(TextureSampleType::Float { filterable: true });
    let layout = BindGroupLayoutDescriptor::new(
        "byo_buffer",
        &BindGroupLayoutEntries::sequential(
            ShaderStages::FRAGMENT,
            (
                uniform_buffer::<Params>(false),
                sampler(SamplerBindingType::Filtering),
                plane,
                plane,
                plane,
            ),
        ),
    );
    let sampler = device.create_sampler(&SamplerDescriptor {
        mag_filter: FilterMode::Linear,
        min_filter: FilterMode::Linear,
        ..default()
    });
    let pipeline = cache.queue_render_pipeline(RenderPipelineDescriptor {
        label: Some("byo_buffer".into()),
        layout: vec![layout.clone()],
        vertex: fullscreen.to_vertex_state(),
        fragment: Some(FragmentState {
            shader: load_embedded_asset!(assets.as_ref(), "convert.wgsl"),
            targets: vec![Some(ColorTargetState {
                format: TextureFormat::Rgba8Unorm,
                blend: None,
                write_mask: ColorWrites::ALL,
            })],
            ..default()
        }),
        ..default()
    });
    commands.insert_resource(ConvertPipeline {
        layout,
        sampler,
        pipeline,
    });
}

fn new_source(device: &RenderDevice, size: UVec2, format: Format) -> Source {
    let planes = format.planes.iter().map(|plane| {
        let size = plane.size(size);
        let texture = device.create_texture(&TextureDescriptor {
            label: Some("byo_buffer"),
            size: Extent3d {
                width: size.x,
                height: size.y,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: plane.texture,
            usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = texture.create_view(&default());
        (texture, view)
    });
    Source {
        size,
        format,
        planes: planes.collect(),
    }
}

fn upload(queue: &RenderQueue, source: &Source, conversion: &Conversion) {
    for upload in &conversion.uploads {
        let plane = source.format.planes[upload.plane];
        let width = plane.size(source.size).x;
        queue.write_texture(
            TexelCopyTextureInfo {
                texture: &source.planes[upload.plane].0,
                mip_level: 0,
                origin: Origin3d {
                    x: 0,
                    y: upload.first_row,
                    z: 0,
                },
                aspect: TextureAspect::All,
            },
            &upload.data,
            TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width * plane.bytes_per_pixel),
                rows_per_image: None,
            },
            Extent3d {
                width,
                height: upload.rows,
                depth_or_array_layers: 1,
            },
        );
    }
}

fn convert(
    mut waiting: ResMut<Waiting>,
    mut buffers: ResMut<Buffers>,
    images: Res<RenderAssets<GpuImage>>,
    pipelines: Res<PipelineCache>,
    convert: Res<ConvertPipeline>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
) {
    if waiting.0.is_empty() {
        return;
    }
    let Some(pipeline) = pipelines.get_render_pipeline(convert.pipeline) else {
        return;
    };
    let waiting = std::mem::take(&mut waiting.0);
    // Where several frames of a buffer have come together, only the last one is drawn.
    let mut last = EntityHashMap::default();
    for (i, conversion) in waiting.iter().enumerate() {
        last.insert(conversion.buffer, i);
    }
    let mut encoder = device.create_command_encoder(&default());
    for (i, conversion) in waiting.iter().enumerate() {
        let (size, format) = (conversion.size, conversion.format);
        let source = buffers.0.entry(conversion.buffer);
        let source = source.or_insert_with(|| new_source(&device, size, format));
        if source.size != size || source.format != format {
            *source = new_source(&device, size, format);
        }
        upload(&queue, source, conversion);
        if last[&conversion.buffer] != i {
            continue;
        }
        let Some(image) = images.get(&conversion.image) else {
            continue;
        };
        let target = image.texture.create_view(&TextureViewDescriptor {
            format: Some(TextureFormat::Rgba8Unorm),
            ..default()
        });
        let mut params = UniformBuffer::from(Params {
            colors: conversion.colors,
            model: format.model as u32,
            swap: format.swap.into(),
            padding: UVec2::ZERO,
        });
        params.write_buffer(&device, &queue);
        // The shader only looks at those that there are.
        let plane = |i: usize| &source.planes.get(i).unwrap_or(&source.planes[0]).1;
        let bind_group = device.create_bind_group(
            "byo_buffer",
            &pipelines.get_bind_group_layout(&convert.layout),
            &BindGroupEntries::sequential((
                params.binding().expect("just written"),
                &convert.sampler,
                plane(0),
                plane(1),
                plane(2),
            )),
        );
        let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
            label: Some("byo_buffer"),
            color_attachments: &[Some(RenderPassColorAttachment {
                view: &target,
                depth_slice: None,
                resolve_target: None,
                ops: Operations::default(),
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &bind_group, &[]);
        pass.draw(0..3, 0..1);
    }
    queue.submit([encoder.finish()]);
}
