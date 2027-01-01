//! `buffer` objects: pictures in memory that a program shares, and draws into again and
//! again. See `BUFFERS.md`.
//!
//! Memory of the GPU is used where it is ([`gpu`]). Otherwise, what is new in a frame is read as soon as the command is processed, so that the program
//! gets its memory back at once. [`render`] then converts it to a texture that can be shown
//! like any other image. The engine has no GPU, and does that itself ([`soft`]).

mod format;
#[cfg(all(target_os = "linux", feature = "gpu"))]
mod gpu;
#[cfg(not(all(target_os = "linux", feature = "gpu")))]
#[path = "no_gpu.rs"]
mod gpu;
pub mod memory;
#[cfg(feature = "gpu")]
pub mod render;
pub mod soft;
pub mod software;

use bevy::asset::RenderAssetUsages;
use bevy::platform::collections::HashMap;
use bevy::prelude::*;
#[cfg(feature = "gpu")]
use bevy::render::{
    renderer::{RenderAdapter, RenderDevice},
    settings::WgpuFeatures,
};
use bevy::window::RequestRedraw;
use byo::{FromProps, ToProps};
use wgpu_types::{Extent3d, TextureDimension, TextureFormat, TextureUsages};

use crate::hdr::Limit;
use crate::hdr::color::{Space, Toning};
use crate::io::StdoutEmitter;
use crate::render::layer::MAX_TEXTURE_SIZE;
use crate::tree::ByoNode;
use format::{Format, Model};
use gpu::{GpuMemory, Support};
use memory::Memory;

#[derive(Component, Debug, Default, Clone, FromProps, ToProps)]
pub struct BufferProps {
    pub shm: Option<String>,
    pub path: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub format: Option<String>,
    /// How it is arranged, if it is memory of the GPU.
    pub modifier: Option<String>,
    /// Bytes per row, for each plane.
    pub stride: Option<String>,
    /// Where each plane begins.
    pub offset: Option<String>,
    /// Counts the pictures.
    pub frame: Option<String>,
    /// What is new since the last one: `x y width height`, repeatedly.
    pub damage: Option<String>,
    /// For YUV: `bt601`, `bt709` or `bt2020`.
    pub color_matrix: Option<String>,
    /// For YUV: `full` or `limited`.
    pub color_range: Option<String>,
    /// What its numbers stand for: `srgb`, `display-p3`, `bt2020-pq`, `bt2020-hlg` or `scrgb-linear`. See `COLOR.md`.
    pub color: Option<String>,
    /// How bright white is in it, in cd/m².
    pub white_luminance: Option<f32>,
    /// The same for the brightest thing in it.
    pub max_luminance: Option<f32>,
}

impl BufferProps {
    fn space(&self) -> Space {
        Space::parse(self.color.as_deref())
    }

    fn toning(&self, limit: Limit) -> Toning {
        let limit = limit.0.unwrap_or(1.0);
        Toning::new(
            self.space(),
            self.white_luminance,
            self.max_luminance,
            limit,
        )
    }

    fn yuv_to_rgb(&self, size: UVec2, format: &Format) -> Mat4 {
        let own = self.color_matrix.as_deref();
        let matrix = own.or(self.space().is_bt2020().then_some("bt2020"));
        yuv_to_rgb(
            matrix,
            self.color_range.as_deref(),
            size.y,
            format.is_rare(),
        )
    }
}

/// What a buffer looks like now.
#[derive(Component, Default)]
pub struct Picture {
    /// What to show. There is none until something could be read.
    pub image: Option<Handle<Image>>,
    pub size: UVec2,
    /// The same with its pixels in memory, if it could be a cursor.
    pub small: Option<Image>,
    format: Option<Format>,
    /// Whether the image has light in floating-point numbers. It only does while a screen shows HDR.
    is_light: bool,
    frame: Option<u64>,
    /// Whether the last frame was memory of the GPU.
    is_gpu: bool,
    /// Whether any frame was. The GPU may still use that when there is another one.
    was_gpu: bool,
}

/// Rows of a plane that are new.
pub struct Upload {
    plane: usize,
    first_row: u32,
    rows: u32,
    /// Without gaps between the rows.
    data: Vec<u8>,
}

/// What has to be drawn into the image of a buffer.
pub struct Conversion {
    buffer: Entity,
    image: Handle<Image>,
    size: UVec2,
    format: Format,
    uploads: Vec<Upload>,
    /// Where the GPU can read it, instead of uploads.
    memory: Option<GpuMemory>,
    release: Option<Release>,
    /// From YUV to RGB, if it is that.
    colors: Mat4,
    toning: Toning,
    /// Whether to write light, or the numbers of sRGB
    #[cfg_attr(not(feature = "gpu"), allow(dead_code))]
    is_light: bool,
}

#[cfg(test)]
impl Conversion {
    pub fn data(&self) -> impl Iterator<Item = Vec<u8>> {
        self.uploads.iter().map(|u| u.data.clone())
    }
}

/// For the render world.
#[derive(Resource, Default)]
pub struct Conversions {
    pub new: Vec<Conversion>,
    /// Those that have failed. This is said after the GPU is done with what was before.
    failed: Vec<(Release, String)>,
}

impl Conversions {
    pub fn is_waiting(&self) -> bool {
        !(self.new.is_empty() && self.failed.is_empty())
    }

    /// The images that are written to in the next frame
    pub fn images(&self) -> impl Iterator<Item = AssetId<Image>> {
        self.new.iter().map(|c| c.image.id())
    }
}

fn numbers<T: std::str::FromStr>(list: Option<&str>) -> Vec<T> {
    let words = list.unwrap_or_default().split([' ', ',']);
    words.filter_map(|word| word.parse().ok()).collect()
}

/// The first and last row (exclusive) of each part that is new. Parts that touch are one.
fn damaged_rows(damage: Option<&str>, height: u32) -> Vec<(u32, u32)> {
    let Some(damage) = damage else {
        return vec![(0, height)];
    };
    let numbers: Vec<f64> = numbers(Some(damage));
    let row = |v: f64| v.clamp(0.0, height as f64) as u32;
    let mut rows: Vec<(u32, u32)> = (numbers.as_chunks::<4>().0.iter())
        .map(|r| (row(r[1].floor()), row((r[1] + r[3]).ceil())))
        .filter(|(from, to)| from < to)
        .collect();
    rows.sort_unstable();
    let mut merged: Vec<(u32, u32)> = Vec::new();
    for (from, to) in rows {
        match merged.last_mut() {
            Some(last) if from <= last.1 => last.1 = last.1.max(to),
            _ => merged.push((from, to)),
        }
    }
    merged
}

/// What to multiply (Y, U, V, 1) with to get RGB.
fn yuv_to_rgb(matrix: Option<&str>, range: Option<&str>, height: u32, is_10_bit: bool) -> Mat4 {
    let (kr, kb) = match matrix {
        Some("bt601") => (0.299, 0.114),
        Some("bt2020") => (0.2627, 0.0593),
        Some("bt709") => (0.2126, 0.0722),
        // What players assume if nobody has told them.
        _ if height < 720 => (0.299, 0.114),
        _ => (0.2126, 0.0722),
    };
    let kg = 1.0 - kr - kb;
    let (r, b) = (2.0 * (1.0 - kr), 2.0 * (1.0 - kb));
    let convert = Mat4::from_cols(
        Vec4::new(1.0, 1.0, 1.0, 0.0),
        Vec4::new(0.0, -b * kb / kg, b, 0.0),
        Vec4::new(r, -r * kr / kg, 0.0, 0.0),
        Vec4::W,
    );
    // The numbers as they are stored, for 0 to 1 in the texture.
    let (steps, max) = match is_10_bit {
        true => (65535.0 / 256.0, 255.75),
        false => (255.0, 255.0),
    };
    let (black, y, uv) = match range {
        Some("full") => (0.0, steps / max, steps / max),
        _ => (16.0 / steps, steps / 219.0, steps / 224.0),
    };
    let middle = 128.0 / steps;
    convert
        * Mat4::from_scale(Vec3::new(y, uv, uv))
        * Mat4::from_translation(-Vec3::new(black, middle, middle))
}

/// What formats with more than 8 bits in several planes need.
#[cfg(feature = "gpu")]
const RARE_FORMATS: WgpuFeatures = WgpuFeatures::TEXTURE_FORMAT_16BIT_NORM;

/// Cursors aren't larger than this.
const MAX_SMALL: u32 = 256;

/// What a small buffer looks like, for uses that aren't drawn by the GPU.
fn small_image(size: UVec2, format: &Format, uploads: &[Upload]) -> Option<Image> {
    let [upload] = uploads else {
        return None;
    };
    let has_bytes = matches!(
        format.planes[0].texture,
        TextureFormat::Bgra8Unorm | TextureFormat::Rgba8Unorm
    );
    let is_whole = upload.rows == size.y && has_bytes;
    if size.max_element() > MAX_SMALL || !is_whole {
        return None;
    }
    let mut data = upload.data.clone();
    for pixel in data.as_chunks_mut::<4>().0 {
        if format.planes[0].texture == TextureFormat::Bgra8Unorm {
            pixel.swap(0, 2);
        }
        match (format.model, pixel[3]) {
            (Model::Rgbx, _) => pixel[3] = 255,
            (_, 0 | 255) => {}
            (_, a) => {
                for color in &mut pixel[..3] {
                    *color = (*color as u32 * 255 / a as u32).min(255) as u8;
                }
            }
        }
    }
    let size = Extent3d {
        width: size.x,
        height: size.y,
        depth_or_array_layers: 1,
    };
    let format = TextureFormat::Rgba8UnormSrgb;
    let usage = RenderAssetUsages::MAIN_WORLD;
    Some(Image::new(size, TextureDimension::D2, data, format, usage))
}

/// The pixels of all cursors so far. Bevy keeps a cursor for each handle for good, so an
/// animation must not have new ones each time.
#[derive(Default)]
pub struct KnownImages(HashMap<(UVec2, Vec<u8>), Handle<Image>>);

impl KnownImages {
    /// Only for what really is a cursor, as it is there for good.
    pub fn handle(&mut self, images: &mut Assets<Image>, image: &Image) -> Handle<Image> {
        let key = (image.size(), image.data.clone().unwrap_or_default());
        let new = || images.add(image.clone());
        self.0.entry(key).or_insert_with(new).clone()
    }
}

/// A texture that buffers are converted to.
fn image(size: UVec2, is_light: bool) -> Image {
    let size = Extent3d {
        width: size.x,
        height: size.y,
        depth_or_array_layers: 1,
    };
    let format = match is_light {
        true => TextureFormat::Rgba16Float,
        false => TextureFormat::Rgba8UnormSrgb,
    };
    let usage = RenderAssetUsages::RENDER_WORLD | RenderAssetUsages::MAIN_WORLD;
    let mut image = Image::new_uninit(size, TextureDimension::D2, format, usage);
    image.texture_descriptor.usage =
        TextureUsages::TEXTURE_BINDING | TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC;
    if !is_light {
        // Colors are written as they are in the buffer, which is encoded already.
        image.texture_descriptor.view_formats = &[TextureFormat::Rgba8Unorm];
    }
    image
}

fn check_format(props: &BufferProps) -> Result<(Format, UVec2), String> {
    let name = props.format.as_deref().unwrap_or("argb8888");
    let format = Format::parse(name).ok_or_else(|| format!("unknown format {name}"))?;
    let size = UVec2::new(props.width.unwrap_or(0), props.height.unwrap_or(0));
    if size.min_element() == 0 || size.max_element() > MAX_TEXTURE_SIZE {
        return Err("bad size".into());
    }
    Ok((format, size))
}

/// Tells a program that its memory isn't used any more.
#[derive(Clone)]
pub struct Release {
    emitter: StdoutEmitter,
    id: String,
    frame: Option<u64>,
}

impl Release {
    fn send(&self, error: Option<String>) {
        let id = &self.id;
        if let Some(e) = &error {
            warn!("can't read {id}: {e}");
        }
        let props: Vec<_> = [
            self.frame.map(|f| byo::Prop::val("frame", f.to_string())),
            error.map(|e| byo::Prop::val("error", e)),
        ]
        .into_iter()
        .flatten()
        .collect();
        self.emitter.frame(|em| em.message("release", id, &props));
    }
}

#[cfg(feature = "gpu")]
fn support(world: &World) -> Support {
    let device = world.get_resource::<RenderDevice>();
    let support = device.zip(world.get_resource::<RenderAdapter>());
    let support = support.map(|(device, adapter)| Support::of(device, adapter));
    support.unwrap_or_default()
}

#[cfg(not(feature = "gpu"))]
fn support(_: &World) -> Support {
    Support::default()
}

/// `?buffer-formats`: what programs can share that draw with the GPU.
pub fn answer_formats(world: &World, seq: u64) {
    let support = support(world);
    let mut props = vec![
        byo::Prop::val("formats", support.list()),
        byo::Prop::val("pid", std::process::id().to_string()),
    ];
    if let Some((major, minor)) = support.device {
        props.push(byo::Prop::val("device", format!("{major}:{minor}")));
    }
    if let Some(emitter) = world.get_resource::<StdoutEmitter>() {
        emitter.frame(|em| em.response("buffer-formats", seq, &props));
    }
}

/// Read what is new. `whole` is for when it isn't known what was there before.
fn read(props: &BufferProps, whole: bool) -> Result<(Format, UVec2, Vec<Upload>), String> {
    let memory = match (&props.shm, &props.path) {
        (Some(name), _) => Memory::Shm(name.clone()),
        (_, Some(path)) => Memory::Path(path.clone()),
        _ => return Err("no memory".into()),
    };
    let (format, size) = check_format(props)?;
    let strides: Vec<u32> = numbers(props.stride.as_deref());
    let offsets: Vec<u64> = numbers(props.offset.as_deref());
    let damage = props.damage.as_deref().filter(|_| !whole);
    let rows = damaged_rows(damage, size.y);

    let source = memory.open().map_err(|e| e.to_string())?;
    let mut uploads = Vec::new();
    let mut end = 0;
    for (i, plane) in format.planes.iter().enumerate() {
        let of_plane = plane.size(size);
        let tight = of_plane.x * plane.bytes_per_pixel;
        let stride = strides.get(i).copied().unwrap_or(tight);
        if stride < tight {
            return Err("the stride is too small".into());
        }
        // Without an offset, planes follow each other.
        let offset = offsets.get(i).copied().unwrap_or(end);
        end = offset.saturating_add(stride as u64 * of_plane.y as u64);
        for (from, to) in &rows {
            let first_row = from / plane.step;
            let rows = to.div_ceil(plane.step) - first_row;
            // What comes after the last row may not exist.
            let length = stride as u64 * (rows as u64 - 1) + tight as u64;
            let start = offset.saturating_add(first_row as u64 * stride as u64);
            source.check(start, length).map_err(|e| e.to_string())?;
            let mut data;
            if stride > tight.saturating_mul(2) {
                // Most of it isn't needed, and could be more than there is memory.
                data = vec![0; tight as usize * rows as usize];
                for (row, data) in data.chunks_exact_mut(tight as usize).enumerate() {
                    let start = start + row as u64 * stride as u64;
                    source.read(start, data).map_err(|e| e.to_string())?;
                }
            } else {
                data = vec![0; length as usize];
                source.read(start, &mut data).map_err(|e| e.to_string())?;
                for row in 1..rows as usize {
                    let at = row * stride as usize;
                    data.copy_within(at..at + tight as usize, row * tight as usize);
                }
                data.truncate(tight as usize * rows as usize);
            }
            uploads.push(Upload {
                plane: i,
                first_row,
                rows,
                data,
            });
        }
    }
    Ok((format, size, uploads))
}

type Opened = (Format, UVec2, Vec<Upload>, Option<GpuMemory>);

/// Memory of the GPU isn't read here.
fn open(props: &BufferProps, modifier: &str) -> Result<Opened, String> {
    let (format, size) = check_format(props)?;
    let path = props.path.as_deref().ok_or("no path")?;
    let strides: Vec<u64> = numbers(props.stride.as_deref());
    let offsets: Vec<u64> = numbers(props.offset.as_deref());
    let memory = GpuMemory::open(path, &offsets, &strides, modifier)?;
    Ok((format, size, Vec::new(), Some(memory)))
}

#[cfg(feature = "gpu")]
fn can_use(world: &World, props: &BufferProps) -> bool {
    let format = props.format.as_deref().and_then(Format::parse);
    let device = world.get_resource::<RenderDevice>();
    !format.is_some_and(|f| f.is_rare())
        || device.is_none_or(|d| d.features().contains(RARE_FORMATS))
}

/// All can be read into memory.
#[cfg(not(feature = "gpu"))]
fn can_use(_: &World, _: &BufferProps) -> bool {
    true
}

/// Read a buffer that has just been changed, and tell the program that it may use its
/// memory again.
pub fn update(world: &mut World, entity: Entity) {
    let Some(props) = world.get::<BufferProps>(entity).cloned() else {
        return;
    };
    let Some(picture) = world.get::<Picture>(entity) else {
        return;
    };
    if props.shm.is_none() && props.path.is_none() {
        // There will be something later.
        return;
    }
    let frame: Option<u64> = props.frame.as_deref().and_then(|f| f.parse().ok());
    let (old_size, old_format, was_light) = (picture.size, picture.format, picture.is_light);
    let is_next = frame.is_some() && picture.frame.and_then(|f| f.checked_add(1)) == frame;
    let follows = is_next && !picture.is_gpu;
    let was_gpu = picture.was_gpu || props.modifier.is_some();
    let result = match &props.modifier {
        _ if !can_use(world, &props) => Err("the GPU can't use this format".into()),
        Some(modifier) => open(&props, modifier),
        None => {
            let is_small = old_size.max_element() <= MAX_SMALL;
            let mut result = read(&props, !follows || is_small);
            let is_other = |f: &Format, s: &UVec2| *s != old_size || Some(*f) != old_format;
            if follows && matches!(&result, Ok((f, s, _)) if is_other(f, s)) {
                result = read(&props, true);
            }
            result.map(|(format, size, uploads)| (format, size, uploads, None))
        }
    };
    let id = world.get::<ByoNode>(entity).and_then(|n| n.id.clone());
    let release = id
        .zip(world.get_resource::<StdoutEmitter>())
        .map(|(id, emitter)| Release {
            emitter: emitter.clone(),
            id,
            frame,
        });

    let error = match result {
        Ok((format, size, uploads, memory)) => {
            let is_gpu = memory.is_some();
            let limit = world.get_resource::<Limit>().copied().unwrap_or_default();
            let is_light = limit.0.is_some() && props.space() != Space::Srgb;
            let old = world.get::<Picture>(entity).and_then(|p| p.image.clone());
            let image = match old {
                Some(image) if size == old_size && is_light == was_light => image,
                _ => world
                    .resource_mut::<Assets<Image>>()
                    .add(image(size, is_light)),
            };
            let small = small_image(size, &format, &uploads);
            let colors = props.yuv_to_rgb(size, &format);
            world.resource_mut::<Conversions>().new.push(Conversion {
                buffer: entity,
                image: image.clone(),
                size,
                format,
                uploads,
                memory,
                // The GPU has to be done with it first.
                release: release.clone().filter(|_| was_gpu),
                colors,
                toning: props.toning(limit),
                is_light,
            });
            world.entity_mut(entity).insert(Picture {
                image: Some(image),
                size,
                small,
                format: Some(format),
                is_light,
                frame,
                is_gpu,
                was_gpu,
            });
            if was_gpu {
                return;
            }
            None
        }
        Err(e) => {
            // The next one can't build on this.
            if let Some(mut picture) = world.get_mut::<Picture>(entity) {
                picture.frame = None;
                picture.was_gpu = was_gpu;
            }
            if was_gpu {
                let failed = release.map(|r| (r, e));
                world.resource_mut::<Conversions>().failed.extend(failed);
                return;
            }
            Some(e)
        }
    };
    if let Some(release) = release {
        release.send(error);
    }
}

/// PostUpdate system: if a screen begins or stops to show HDR, or can show more or less of it, what isn't in sRGB is
/// converted again. Memory of the GPU isn't there anymore, so that has to wait for the next frame of the program.
pub fn follow_light(
    limit: Res<Limit>,
    mut buffers: Query<(Entity, &BufferProps, &mut Picture)>,
    mut images: ResMut<Assets<Image>>,
    mut conversions: ResMut<Conversions>,
    mut redraw: MessageWriter<RequestRedraw>,
) {
    if !limit.is_changed() {
        return;
    }
    for (buffer, props, mut picture) in &mut buffers {
        let Some(format) = picture.format else {
            continue;
        };
        if picture.is_gpu || props.space() == Space::Srgb {
            continue;
        }
        let is_light = limit.0.is_some();
        if picture.is_light != is_light {
            picture.image = Some(images.add(image(picture.size, is_light)));
            picture.is_light = is_light;
        }
        let Some(image) = picture.image.clone() else {
            continue;
        };
        conversions.new.push(Conversion {
            buffer,
            image,
            size: picture.size,
            format,
            // The renderer still has them.
            uploads: Vec::new(),
            memory: None,
            release: None,
            colors: props.yuv_to_rgb(picture.size, &format),
            toning: props.toning(*limit),
            is_light,
        });
        redraw.write(RequestRedraw);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_of_videos() {
        let near = |color: Vec4, expected: Vec3| {
            let difference = (color.truncate() - expected).abs().max_element();
            assert!(difference < 0.005, "{color} isn't {expected}");
        };
        let bt709 = Some("bt709");
        for (is_10_bit, unit) in [(false, 1.0_f32 / 255.0), (true, 256.0 / 65535.0)] {
            let limited = yuv_to_rgb(bt709, None, 0, is_10_bit);
            let color = |y: f32, u: f32, v: f32| Vec4::new(y * unit, u * unit, v * unit, 1.0);
            near(limited * color(16.0, 128.0, 128.0), Vec3::ZERO);
            near(limited * color(235.0, 128.0, 128.0), Vec3::ONE);
            near(limited * color(62.6, 102.3, 240.0), Vec3::X);
            let full = yuv_to_rgb(Some("bt601"), Some("full"), 0, is_10_bit);
            near(full * color(76.2, 85.0, 255.5), Vec3::X);
        }
    }
}
