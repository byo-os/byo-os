//! The render world's side of buffers: uploads, and the conversion to an image.

use std::collections::VecDeque;
use std::sync::mpsc::{Sender, channel};

use bevy::asset::{embedded_asset, load_embedded_asset};
use bevy::core_pipeline::FullscreenShader;
use bevy::ecs::entity::EntityHashMap;
use bevy::prelude::*;
use bevy::render::render_asset::{RenderAssets, prepare_assets};
use bevy::render::render_resource::binding_types::{sampler, texture_2d, uniform_buffer};
use bevy::render::render_resource::*;
use bevy::render::renderer::{RenderAdapter, RenderDevice, RenderQueue};
use bevy::render::texture::GpuImage;
use bevy::render::{ExtractSchedule, MainWorld, Render, RenderApp, RenderStartup, RenderSystems};

use wgpu::SubmissionIndex;

use crate::software::gpu::Converted;

use super::gpu::{self, Import, Support};
use super::{BufferProps, Conversion, Conversions, Release, format::Format};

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
            .init_resource::<Imports>()
            .add_systems(
                RenderStartup,
                (init_pipeline, |mut commands: Commands| {
                    commands.init_resource::<Releases>();
                }),
            )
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
struct Waiting {
    conversions: Vec<Conversion>,
    done: Done,
}

/// What to tell programs, and what has gone wrong.
type Done = Vec<(Release, Option<String>)>;

/// The textures that memory is copied to, for each buffer.
#[derive(Resource, Default)]
struct Buffers(EntityHashMap<Source>);

/// Memory of the GPU that was used last, for each buffer. Programs use a few in turn.
#[derive(Resource, Default)]
struct Imports(EntityHashMap<VecDeque<Import>>);

/// How many of them are kept.
const MAX_IMPORTS: usize = 6;

/// Tells programs when the GPU doesn't read their memory any more.
#[derive(Resource)]
struct Releases(Sender<(SubmissionIndex, Done)>);

impl FromWorld for Releases {
    fn from_world(world: &mut World) -> Self {
        let device = world.resource::<RenderDevice>().clone();
        let (sender, receiver) = channel::<(SubmissionIndex, Done)>();
        // Waiting in a system would hold up the next frame.
        let wait = move || {
            for (submission, releases) in receiver {
                let done = device.poll(PollType::Wait {
                    submission_index: Some(submission),
                    timeout: None,
                });
                if let Err(e) = done {
                    warn!("can't wait for the GPU: {e}");
                }
                releases.into_iter().for_each(|(r, e)| r.send(e));
            }
        };
        let thread = std::thread::Builder::new().name("buffer-release".into());
        thread.spawn(wait).expect("can't start a thread");
        Self(sender)
    }
}

struct Source {
    size: UVec2,
    format: Format,
    planes: Vec<(Texture, TextureView)>,
}

fn extract(
    mut world: ResMut<MainWorld>,
    mut waiting: ResMut<Waiting>,
    mut buffers: ResMut<Buffers>,
    mut imports: ResMut<Imports>,
) {
    let new = std::mem::take(&mut *world.resource_mut::<Conversions>());
    waiting.conversions.extend(new.new);
    let failed = new.failed.into_iter().map(|(r, e)| (r, Some(e)));
    waiting.done.extend(failed);
    let exists = |buffer: Entity| world.get::<BufferProps>(buffer).is_some();
    buffers.0.retain(|buffer, _| exists(*buffer));
    imports.0.retain(|buffer, _| exists(*buffer));
    waiting.conversions.retain(|c| exists(c.buffer));
}

/// The same as in `convert.wgsl`.
#[derive(ShaderType)]
struct Params {
    colors: Mat4,
    primaries: Mat4,
    model: u32,
    swap: u32,
    curve: u32,
    is_light: u32,
    light: f32,
    peak: f32,
    limit: f32,
    gamma: f32,
}

impl Params {
    fn new(conversion: &Conversion) -> Self {
        let (format, toning) = (conversion.format, conversion.toning);
        Self {
            colors: conversion.colors,
            primaries: toning.primaries,
            model: format.model as u32,
            swap: format.swap.into(),
            curve: toning.curve,
            is_light: conversion.is_light.into(),
            light: toning.light,
            peak: toning.peak,
            limit: toning.limit,
            gamma: toning.gamma,
        }
    }
}

#[derive(Resource)]
struct ConvertPipeline {
    layout: BindGroupLayoutDescriptor,
    sampler: Sampler,
    pipeline: CachedRenderPipelineId,
    /// The same for images with light. There is none before one is needed.
    light: Option<CachedRenderPipelineId>,
    shader: Handle<Shader>,
    vertex: VertexState,
}

impl ConvertPipeline {
    fn queue(&mut self, cache: &PipelineCache) -> CachedRenderPipelineId {
        let light = &mut self.light;
        *light.get_or_insert_with(|| {
            let (shader, vertex) = (self.shader.clone(), self.vertex.clone());
            let layout = self.layout.clone();
            cache.queue_render_pipeline(pipeline(layout, shader, vertex, LIGHT))
        })
    }
}

/// Of images with light
const LIGHT: TextureFormat = TextureFormat::Rgba16Float;

fn pipeline(
    layout: BindGroupLayoutDescriptor,
    shader: Handle<Shader>,
    vertex: VertexState,
    format: TextureFormat,
) -> RenderPipelineDescriptor {
    RenderPipelineDescriptor {
        label: Some("byo_buffer".into()),
        layout: vec![layout],
        vertex,
        fragment: Some(FragmentState {
            shader,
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
    let shader: Handle<Shader> = load_embedded_asset!(assets.as_ref(), "convert.wgsl");
    let vertex = fullscreen.to_vertex_state();
    let encoded = TextureFormat::Rgba8Unorm;
    let pipeline = pipeline(layout.clone(), shader.clone(), vertex.clone(), encoded);
    commands.insert_resource(ConvertPipeline {
        layout,
        sampler,
        pipeline: cache.queue_render_pipeline(pipeline),
        light: None,
        shader,
        vertex,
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

#[allow(clippy::too_many_arguments)]
fn convert(
    mut waiting: ResMut<Waiting>,
    mut buffers: ResMut<Buffers>,
    mut imports: ResMut<Imports>,
    images: Res<RenderAssets<GpuImage>>,
    pipelines: Res<PipelineCache>,
    mut convert: ResMut<ConvertPipeline>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    releases: Res<Releases>,
    adapter: Res<RenderAdapter>,
    (mut support, mut converted): (Local<Option<Support>>, Option<ResMut<Converted>>),
) {
    if waiting.conversions.is_empty() && waiting.done.is_empty() {
        return;
    }
    let Some(pipeline) = pipelines.get_render_pipeline(convert.pipeline) else {
        return;
    };
    let light_pipeline = match waiting.conversions.iter().any(|c| c.is_light) {
        true => {
            let id = convert.queue(&pipelines);
            match pipelines.get_render_pipeline(id) {
                Some(pipeline) => pipeline,
                None => return,
            }
        }
        false => pipeline,
    };
    let mut done = std::mem::take(&mut waiting.done);
    let waiting = std::mem::take(&mut waiting.conversions);
    // Where several frames of a buffer have come together, only the last one is drawn.
    let mut last = EntityHashMap::default();
    for (i, conversion) in waiting.iter().enumerate() {
        last.insert(conversion.buffer, i);
    }
    if let Some(converted) = &mut converted {
        converted.0.extend(waiting.iter().map(|c| c.image.id()));
    }
    let mut used: Vec<(Entity, usize)> = Vec::new();
    let mut encoder = device.create_command_encoder(&default());
    for (i, conversion) in waiting.iter().enumerate() {
        let (size, format) = (conversion.size, conversion.format);
        let is_last = last[&conversion.buffer] == i;
        done.extend(conversion.release.clone().map(|r| (r, None)));
        let views: Vec<&TextureView> = if let Some(memory) = &conversion.memory {
            if !is_last {
                continue;
            }
            let imports = imports.0.entry(conversion.buffer).or_default();
            let known = imports.iter().position(|i| i.is_of(memory, format, size));
            let import = match known.and_then(|i| imports.remove(i)) {
                Some(import) => Ok(import),
                None => {
                    // What it had before it was resized doesn't come back.
                    imports.retain(|i| i.is_like(format, size));
                    let support = support.get_or_insert_with(|| Support::of(&device, &adapter));
                    Import::new(&device, support, memory, format, size)
                }
            };
            match import {
                Ok(import) => imports.push_back(import),
                Err(e) => {
                    if let (Some(_), Some((_, error))) = (&conversion.release, done.last_mut()) {
                        *error = Some(e);
                    }
                    continue;
                }
            }
            if imports.len() > MAX_IMPORTS {
                imports.pop_front();
            }
            used.push((conversion.buffer, imports.len() - 1));
            imports[imports.len() - 1].views.iter().collect()
        } else {
            imports.0.remove(&conversion.buffer);
            let source = buffers.0.entry(conversion.buffer);
            let source = source.or_insert_with(|| new_source(&device, size, format));
            if source.size != size || source.format != format {
                *source = new_source(&device, size, format);
            }
            upload(&queue, source, conversion);
            if !is_last {
                continue;
            }
            source.planes.iter().map(|(_, view)| view).collect()
        };
        let Some(image) = images.get(&conversion.image) else {
            continue;
        };
        let (pipeline, target) = match conversion.is_light {
            true => (light_pipeline, LIGHT),
            false => (pipeline, TextureFormat::Rgba8Unorm),
        };
        let target = image.texture.create_view(&TextureViewDescriptor {
            format: Some(target),
            ..default()
        });
        let mut params = UniformBuffer::from(Params::new(conversion));
        params.write_buffer(&device, &queue);
        // The shader only looks at those that there are.
        let plane = |i: usize| *views.get(i).unwrap_or(&views[0]);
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
    let used: Vec<&Import> = used.iter().map(|(b, i)| &imports.0[b][*i]).collect();
    let submission = queue.submit([
        gpu::hand_over(&device, &used, true),
        encoder.finish(),
        gpu::hand_over(&device, &used, false),
    ]);
    if done.is_empty() {
        return;
    }
    if releases.0.send((submission, done)).is_err() {
        error!("nobody can be told that the GPU is done");
    }
}
