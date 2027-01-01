//! Has a GPU show what was drawn without it, for as long as someone has chosen that.
//!
//! Each window already has a surface of the GPU, and some systems can't put anything else into it then. So its picture is
//! uploaded, and [`reduce`](crate::render::backdrop) draws it. All else goes to the render world as always, so that it can go
//! on at any time, but no camera draws anything there. Pictures that only the GPU has are read back.

use std::collections::HashSet;
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};

use bevy::asset::AssetId;
use bevy::ecs::entity::EntityHashMap;
use bevy::prelude::*;
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_resource::{
    BufferDescriptor, BufferUsages, CommandEncoderDescriptor, Extent3d, MapMode, Origin3d,
    PollType, TexelCopyBufferInfo, TexelCopyBufferLayout, TexelCopyTextureInfo, Texture,
    TextureAspect, TextureDescriptor, TextureDimension, TextureFormat, TextureUsages, TextureView,
};
use bevy::render::renderer::{RenderDevice, RenderQueue};
use bevy::render::texture::GpuImage;
use bevy::render::{Render, RenderApp, RenderSystems};
use byo_raster::{IRect, Pixmap};
use wgpu::SubmissionIndex;

use super::output::{Fill, Memory, Output};
use crate::render::skip::NeedsFrame;
use crate::screens::Shows;
use crate::wake::Waker;

/// What both worlds know
#[derive(Resource, Clone, Default)]
pub struct Pages(Arc<Mutex<Shared>>);

#[derive(Default)]
struct Shared {
    windows: EntityHashMap<Page>,
    /// Something is new for the render world.
    is_due: bool,
    /// Pictures whose pixels are needed
    asked: HashSet<AssetId<Image>>,
    /// Those that have come
    read: Vec<(AssetId<Image>, Pixmap)>,
}

/// The picture of a window
#[derive(Default)]
struct Page {
    size: UVec2,
    bytes: Vec<u8>,
    news: Vec<IRect>,
}

impl Pages {
    fn lock(&self) -> MutexGuard<'_, Shared> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Where the picture of a window goes
    pub fn page(&self, window: Entity) -> Box<dyn Output> {
        Box::new(ToPage {
            pages: self.clone(),
            window,
        })
    }

    /// The render world has to hear of this frame, even if nothing in it looks different.
    pub fn set_due(&self) {
        self.lock().is_due = true;
    }

    /// Have them read, and again whenever they change.
    pub fn ask(&self, images: impl IntoIterator<Item = AssetId<Image>>) {
        self.lock().asked.extend(images);
    }

    /// The pixels that have come since the last time
    pub fn take(&self) -> Vec<(AssetId<Image>, Pixmap)> {
        std::mem::take(&mut self.lock().read)
    }

    /// Nothing of this is needed while the GPU draws everything.
    pub fn clear(&self) {
        *self.lock() = Shared::default();
    }
}

struct ToPage {
    pages: Pages,
    window: Entity,
}

impl Output for ToPage {
    fn show(&mut self, size: UVec2, fill: &mut Fill) -> Result<(), String> {
        let mut shared = self.pages.lock();
        shared.is_due = true;
        let page = shared.windows.entry(self.window).or_default();
        let stride = size.x as usize * 4;
        let mut age = 1;
        if page.size != size {
            page.size = size;
            page.bytes = vec![0; stride * size.y as usize];
            page.news.clear();
            age = 0;
        }
        let bytes = &mut page.bytes;
        let new = fill(Memory { bytes, stride, age });
        page.news.extend(new);
        Ok(())
    }
}

impl Drop for ToPage {
    fn drop(&mut self) {
        self.pages.lock().windows.remove(&self.window);
    }
}

pub fn build(app: &mut App) {
    let pages = Pages::default();
    app.insert_resource(pages.clone());
    let waker = app.world().get_resource::<Waker>().cloned();
    let needs_frame = app.world().get_resource::<NeedsFrame>().cloned();
    let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
        return;
    };
    render_app
        .insert_resource(pages)
        .insert_resource(Reader {
            thread: None,
            watched: HashSet::new(),
            waker,
            needs_frame,
        })
        .init_resource::<Shown>()
        .init_resource::<Converted>()
        .add_systems(
            Render,
            (
                upload.in_set(RenderSystems::PrepareResources),
                read.in_set(RenderSystems::Cleanup),
            ),
        );
}

/// Have the render world take what is new, without anything that would be drawn there.
pub fn extract(world: &mut World, extract: impl FnOnce(&mut World)) {
    let Some(pages) = world.get_resource::<Pages>().cloned() else {
        return;
    };
    if !std::mem::take(&mut pages.lock().is_due) {
        return;
    }
    let mut cameras = world.query_filtered::<(Entity, &mut Camera), Without<Shows>>();
    let mut paused = Vec::new();
    for (entity, mut camera) in cameras.iter_mut(world) {
        if camera.is_active {
            camera.bypass_change_detection().is_active = false;
            paused.push(entity);
        }
    }
    extract(world);
    for entity in paused {
        if let Ok((_, mut camera)) = cameras.get_mut(world, entity) {
            camera.bypass_change_detection().is_active = true;
        }
    }
}

/// The pictures of windows on the GPU
#[derive(Resource, Default)]
pub struct Shown(EntityHashMap<(UVec2, Texture, TextureView)>);

impl Shown {
    pub fn get(&self, window: Entity) -> Option<&TextureView> {
        self.0.get(&window).map(|(_, _, view)| view)
    }
}

pub fn upload(
    pages: Res<Pages>,
    mut shown: ResMut<Shown>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
) {
    let mut shared = pages.lock();
    shown.0.retain(|w, _| shared.windows.contains_key(w));
    for (window, page) in &mut shared.windows {
        let extent = |size: UVec2| Extent3d {
            width: size.x,
            height: size.y,
            depth_or_array_layers: 1,
        };
        let size = page.size;
        let old = shown.0.get(window).filter(|(old, ..)| *old == size);
        let is_new = old.is_none();
        if is_new {
            let texture = device.create_texture(&TextureDescriptor {
                label: Some("byo_page"),
                size: extent(size),
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format: TextureFormat::Bgra8UnormSrgb,
                usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
                view_formats: &[],
            });
            let view = texture.create_view(&default());
            shown.0.insert(*window, (size, texture, view));
        }
        let Some((_, texture, _)) = shown.0.get(window) else {
            continue;
        };
        let mut news = std::mem::take(&mut page.news);
        if is_new {
            news = vec![IRect::new(0, 0, size.x as i32, size.y as i32)];
        }
        for rect in news.iter().filter(|r| !r.is_empty()) {
            let (x, y) = (rect.x0 as u32, rect.y0 as u32);
            let to = TexelCopyTextureInfo {
                texture,
                mip_level: 0,
                origin: Origin3d { x, y, z: 0 },
                aspect: TextureAspect::All,
            };
            let layout = TexelCopyBufferLayout {
                offset: u64::from(y * size.x + x) * 4,
                bytes_per_row: Some(size.x * 4),
                rows_per_image: None,
            };
            let part = extent(UVec2::new(rect.width() as u32, rect.height() as u32));
            queue.write_texture(to, &page.bytes, layout, part);
        }
    }
}

/// The images that buffers were converted to in this frame
#[derive(Resource, Default)]
pub struct Converted(pub Vec<AssetId<Image>>);

#[derive(Resource)]
struct Reader {
    /// Waits for the GPU, which would hold up the next frame otherwise.
    thread: Option<Sender<(SubmissionIndex, Box<dyn FnOnce() + Send>)>>,
    /// Those that are read each time that they change
    watched: HashSet<AssetId<Image>>,
    waker: Option<Waker>,
    needs_frame: Option<NeedsFrame>,
}

fn read(
    pages: Res<Pages>,
    mut reader: ResMut<Reader>,
    mut converted: ResMut<Converted>,
    images: Res<RenderAssets<GpuImage>>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
) {
    let converted = std::mem::take(&mut converted.0);
    let reader = &mut *reader;
    let mut shared = pages.lock();
    if shared.windows.is_empty() && shared.asked.is_empty() {
        reader.watched.clear();
        return;
    }
    let mut due: HashSet<AssetId<Image>> = converted.into_iter().collect();
    due.retain(|id| reader.watched.contains(id));
    // What isn't there yet comes later.
    due.extend(shared.asked.extract_if(|id| images.get(*id).is_some()));
    drop(shared);
    reader.watched.retain(|id| images.get(*id).is_some());
    for id in due {
        reader.watched.insert(id);
        let Some(image) = images.get(id) else {
            continue;
        };
        let Some(convert) = pixels_of(image.texture.format()) else {
            debug!("{id} has a format that can't be read");
            continue;
        };
        if !image.texture.usage().contains(TextureUsages::COPY_SRC) {
            debug!("{id} can't be read");
            continue;
        }
        let size = UVec2::new(image.texture.width(), image.texture.height());
        let bytes = image.texture.format().block_copy_size(None).unwrap_or(4) as usize;
        let row = (size.x as usize * bytes).next_multiple_of(256);
        let buffer = device.create_buffer(&BufferDescriptor {
            label: Some("byo_read"),
            size: (row * size.y as usize) as u64,
            usage: BufferUsages::MAP_READ | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&CommandEncoderDescriptor::default());
        encoder.copy_texture_to_buffer(
            image.texture.as_image_copy(),
            TexelCopyBufferInfo {
                buffer: &buffer,
                layout: TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row as u32),
                    rows_per_image: None,
                },
            },
            Extent3d {
                width: size.x,
                height: size.y,
                depth_or_array_layers: 1,
            },
        );
        let index = queue.submit([encoder.finish()]);
        let (sender, is_mapped) = channel();
        buffer.slice(..).map_async(MapMode::Read, move |result| {
            let _ = sender.send(result.is_ok());
        });
        let (pages, waker) = (pages.clone(), reader.waker.clone());
        let needs_frame = reader.needs_frame.clone();
        let finish = move || {
            if is_mapped.try_recv() != Ok(true) {
                return;
            }
            let Ok(data) = buffer.slice(..).get_mapped_range() else {
                return;
            };
            let rows = data.chunks_exact(row);
            let all = rows.flat_map(|r| r[..size.x as usize * bytes].chunks_exact(bytes));
            let pixels = Pixmap::from_pixels(size, all.map(convert).collect());
            pages.lock().read.push((id, pixels));
            if let Some(needs_frame) = needs_frame {
                needs_frame.set();
            }
            if let Some(waker) = waker {
                waker.wake();
            }
        };
        let thread = reader.thread.get_or_insert_with(|| wait(device.clone()));
        let _ = thread.send((index, Box::new(finish)));
    }
}

fn wait(device: RenderDevice) -> Sender<(SubmissionIndex, Box<dyn FnOnce() + Send>)> {
    let (sender, receiver) = channel::<(SubmissionIndex, Box<dyn FnOnce() + Send>)>();
    let work = move || {
        for (index, finish) in receiver {
            let done = device.poll(PollType::Wait {
                submission_index: Some(index),
                timeout: None,
            });
            match done {
                Ok(_) => finish(),
                Err(e) => warn!("can't wait for the GPU: {e}"),
            }
        }
    };
    let thread = std::thread::Builder::new().name("read-pictures".into());
    thread.spawn(work).expect("can't start a thread");
    sender
}

/// How a pixel becomes one of ours, if that is possible
fn pixels_of(format: TextureFormat) -> Option<fn(&[u8]) -> u32> {
    Some(match format {
        TextureFormat::Rgba8UnormSrgb | TextureFormat::Rgba8Unorm => {
            |p| u32::from_le_bytes([p[2], p[1], p[0], p[3]])
        }
        TextureFormat::Bgra8UnormSrgb | TextureFormat::Bgra8Unorm => {
            |p| u32::from_le_bytes([p[0], p[1], p[2], p[3]])
        }
        TextureFormat::Rgba16Float => |p| {
            let part = |i: usize| half::f16::from_le_bytes([p[i], p[i + 1]]).to_f32();
            let light = Vec4::new(part(0), part(2), part(4), part(6));
            byo_raster::encode(light.clamp(Vec4::ZERO, Vec4::ONE))
        },
        _ => return None,
    })
}
