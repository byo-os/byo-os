//! The render world's side of copies: it has the GPU copy what it has drawn into memory, and the thread waits for that.

use std::collections::HashMap;
use std::io;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bevy::prelude::*;
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_resource::{
    Buffer, BufferDescriptor, BufferUsages, CommandEncoderDescriptor, Extent3d, MapMode, Origin3d,
    PollType, TexelCopyBufferInfo, TexelCopyBufferLayout, TexelCopyTextureInfo, TextureAspect,
    TextureFormat,
};
use bevy::render::renderer::{RenderDevice, RenderQueue};
use bevy::render::texture::GpuImage;
use bevy::render::{ExtractSchedule, MainWorld, Render, RenderApp, RenderSystems};

use super::{Copy, From, MOST_SEEN, Outputs, Picture, Seen, Shared, Taken, Work, areas, lock};
use crate::render::backdrop::Painted;
use crate::render::keep::Changed;

pub(super) fn build(app: &mut App) {
    let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
        return;
    };
    render_app
        .init_resource::<Copies>()
        .add_systems(ExtractSchedule, extract)
        .add_systems(Render, copy.in_set(RenderSystems::Cleanup));
}

/// Pixels that the GPU copies into memory
pub(super) struct Reading {
    device: RenderDevice,
    buffer: Buffer,
    /// 0 while it isn't there yet, 1 if it is, and 2 if it never will be
    state: Arc<AtomicU8>,
}

#[derive(Resource, Default)]
struct Copies {
    due: Vec<Copy>,
    seen: HashMap<Entity, Seen>,
    worker: Option<Sender<Work>>,
    shared: Arc<Mutex<Shared>>,
}

fn extract(mut world: ResMut<MainWorld>, mut copies: ResMut<Copies>) {
    let Some(mut outputs) = world.get_resource_mut::<Outputs>() else {
        return;
    };
    let outputs = outputs.bypass_change_detection();
    if outputs.due.is_empty() {
        return;
    }
    copies.due.append(&mut outputs.due);
    copies.worker = outputs.worker.clone();
    copies.shared = outputs.shared.clone();
}

/// Everything of this frame was sent to the GPU, so the copies are of what is on the screen now.
fn copy(
    mut copies: ResMut<Copies>,
    (changed, painted): (Res<Changed>, Res<Painted>),
    images: Res<RenderAssets<GpuImage>>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
) {
    let copies = &mut *copies;
    // Nobody says here which are gone. Without knowing, all of them only get a whole one once.
    if copies.seen.len() > MOST_SEEN {
        copies.seen.clear();
    }
    let parts = painted.parts(changed.frame);
    for seen in copies.seen.values_mut() {
        seen.add(parts.as_deref());
    }
    for due in std::mem::take(&mut copies.due) {
        let entity = due.taken.entity;
        let areas = areas(&mut copies.seen, &due);
        if areas.as_ref().is_some_and(Vec::is_empty) {
            // It was only drawn for something else.
            lock(&copies.shared).done.push((entity, false));
            if let Some(waker) = &due.taken.waker {
                waker.wake();
            }
            continue;
        }
        let picture = images.get(due.image).and_then(|image| {
            let all = URect::new(0, 0, image.texture.width(), image.texture.height());
            let part = due.part.intersect(all);
            let whole = URect::from_corners(UVec2::ZERO, part.size());
            let areas = areas.filter(|_| part == due.part);
            let areas = areas.unwrap_or_else(|| vec![whole]);
            (!part.is_empty()).then(|| read(&device, &queue, image, part, areas, due.taken))
        });
        let is_sent = match (picture, &copies.worker) {
            (Some(picture), Some(worker)) => worker.send(Work::Picture(Box::new(picture))).is_ok(),
            _ => false,
        };
        if !is_sent {
            copies.seen.remove(&entity);
            lock(&copies.shared).done.push((entity, true));
        }
    }
}

/// Rows in memory have to be a multiple of this.
const ROW: usize = 256;

fn read(
    device: &RenderDevice,
    queue: &RenderQueue,
    image: &GpuImage,
    part: URect,
    areas: Vec<URect>,
    taken: Taken,
) -> Picture {
    let size = part.size();
    let is_hdr = image.texture.format() == TextureFormat::Rgba16Float;
    let length: usize = areas.iter().map(|a| length_of(a, is_hdr)).sum();
    let buffer = device.create_buffer(&BufferDescriptor {
        label: Some("byo_screen"),
        size: length as u64,
        usage: BufferUsages::MAP_READ | BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&CommandEncoderDescriptor {
        label: Some("byo_screen"),
    });
    let mut offset = 0;
    for area in &areas {
        encoder.copy_texture_to_buffer(
            TexelCopyTextureInfo {
                texture: &image.texture,
                mip_level: 0,
                origin: Origin3d {
                    x: part.min.x + area.min.x,
                    y: part.min.y + area.min.y,
                    z: 0,
                },
                aspect: TextureAspect::All,
            },
            TexelCopyBufferInfo {
                buffer: &buffer,
                layout: TexelCopyBufferLayout {
                    offset: offset as u64,
                    bytes_per_row: Some(row(area, is_hdr) as u32),
                    rows_per_image: None,
                },
            },
            Extent3d {
                width: area.width(),
                height: area.height(),
                depth_or_array_layers: 1,
            },
        );
        offset += length_of(area, is_hdr);
    }
    queue.submit([encoder.finish()]);
    let state = Arc::new(AtomicU8::new(0));
    let new = state.clone();
    buffer.slice(..).map_async(MapMode::Read, move |result| {
        new.store(if result.is_ok() { 1 } else { 2 }, Ordering::Release);
    });
    Picture {
        from: From::Gpu(Reading {
            device: device.clone(),
            buffer,
            state,
        }),
        size,
        areas,
        is_hdr,
        taken,
    }
}

/// For a pixel
fn bytes(is_hdr: bool) -> usize {
    if is_hdr { 8 } else { 4 }
}

/// From one row of an area to the next, in bytes
fn row(area: &URect, is_hdr: bool) -> usize {
    (area.width() as usize * bytes(is_hdr)).next_multiple_of(ROW)
}

fn length_of(area: &URect, is_hdr: bool) -> usize {
    row(area, is_hdr) * area.height() as usize
}

/// How often to look whether the GPU is done, and for how long at most
const WAIT: Duration = Duration::from_millis(1);
const PATIENCE: Duration = Duration::from_secs(5);

impl Reading {
    /// What the GPU has copied into memory, as pixels for each area
    pub fn wait(&self, areas: &[URect], is_hdr: bool) -> io::Result<Vec<(URect, Vec<u8>)>> {
        let Self {
            device,
            buffer,
            state,
        } = self;
        let since = Instant::now();
        while state.load(Ordering::Acquire) == 0 {
            if since.elapsed() > PATIENCE {
                return Err(io::Error::other("the GPU doesn't answer"));
            }
            // Waiting for the GPU with a timeout can fail an assertion in wgpu.
            let _ = device.poll(PollType::Poll);
            std::thread::sleep(WAIT);
        }
        if state.load(Ordering::Acquire) != 1 {
            return Err(io::Error::other("the GPU has no memory for it"));
        }
        let mapped = buffer.slice(..).get_mapped_range();
        let mapped = mapped.map_err(|e| io::Error::other(format!("{e:?}")))?;
        let mut all = Vec::with_capacity(areas.len());
        let mut offset = 0;
        for area in areas {
            let width = area.width() as usize * bytes(is_hdr);
            let length = length_of(area, is_hdr);
            let mut data = Vec::with_capacity(width * area.height() as usize);
            for row in mapped[offset..offset + length].chunks_exact(row(area, is_hdr)) {
                data.extend_from_slice(&row[..width]);
            }
            offset += length;
            all.push((*area, data));
        }
        drop(mapped);
        buffer.unmap();
        Ok(all)
    }
}
