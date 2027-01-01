//! What `convert.wgsl` does, without a GPU: for the engine, whose hosts get pictures as pixels.

use bevy::ecs::entity::EntityHashMap;
use bevy::prelude::*;
use bevy::render::render_resource::TextureFormat;
use half::f16;

use super::format::{Format, Model, Plane};
use super::{BufferProps, Conversion, Conversions, Upload};
use crate::hdr::color::Toning;

/// The planes of videos, as a part of them can be new
#[derive(Default)]
pub struct Planes(EntityHashMap<Vec<Vec<u8>>>);

/// PostUpdate system: makes the pictures of all buffers that have changed.
pub fn convert(
    mut conversions: ResMut<Conversions>,
    mut images: ResMut<Assets<Image>>,
    mut planes: Local<Planes>,
    buffers: Query<(), With<BufferProps>>,
) {
    if !conversions.is_waiting() {
        return;
    }
    let Conversions { new, failed } = std::mem::take(&mut *conversions);
    planes.0.retain(|buffer, _| buffers.contains(*buffer));
    for mut conversion in new {
        let release = conversion.release.take();
        let Some(mut image) = images.get_mut(&conversion.image) else {
            continue;
        };
        let length = conversion.size.element_product() as usize * 4;
        let into = image.data.get_or_insert_default();
        into.resize(length, 0);
        let error = match conversion.memory {
            Some(_) => Some("only the GPU can read this".to_owned()),
            None => {
                draw(&conversion, &mut planes.0, into);
                None
            }
        };
        if let Some(release) = release {
            release.send(error);
        }
    }
    for (release, error) in failed {
        release.send(Some(error));
    }
}

fn draw(conversion: &Conversion, known: &mut EntityHashMap<Vec<Vec<u8>>>, into: &mut [u8]) {
    let (size, format) = (conversion.size, conversion.format);
    let row = size.x as usize * 4;
    if matches!(format.model, Model::Rgba | Model::Rgbx) {
        known.remove(&conversion.buffer);
        for upload in &conversion.uploads {
            let start = upload.first_row as usize * row;
            let pixels = into[start..].as_chunks_mut::<4>().0;
            colors(format, &conversion.toning, &upload.data, pixels);
        }
        return;
    }
    let planes = known.entry(conversion.buffer).or_default();
    planes.resize(format.planes.len(), Vec::new());
    for (data, plane) in planes.iter_mut().zip(format.planes) {
        data.resize(row_of(plane, size) * plane.size(size).y as usize, 0);
    }
    for upload in &conversion.uploads {
        let start = upload.first_row as usize * row_of(&format.planes[upload.plane], size);
        planes[upload.plane][start..][..upload.data.len()].copy_from_slice(&upload.data);
    }
    for (from, to) in rows(&conversion.uploads, format, size) {
        for y in from..to {
            let pixels = &mut into[y as usize * row..][..row];
            video(conversion, planes, y, pixels.as_chunks_mut::<4>().0);
        }
    }
}

/// How many bytes a row of a plane has
fn row_of(plane: &Plane, size: UVec2) -> usize {
    (plane.size(size).x * plane.bytes_per_pixel) as usize
}

/// Those of the picture that some plane has something new for
fn rows(uploads: &[Upload], format: Format, size: UVec2) -> Vec<(u32, u32)> {
    let of = |upload: &Upload| {
        let step = format.planes[upload.plane].step;
        let end = (upload.first_row + upload.rows) * step;
        (upload.first_row * step, end.min(size.y))
    };
    let mut all: Vec<_> = uploads.iter().map(of).collect();
    all.sort_unstable();
    all.dedup_by(|next, last| {
        let touches = next.0 <= last.1;
        if touches {
            last.1 = last.1.max(next.1);
        }
        touches
    });
    all
}

fn byte(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// Numbers from 0 to 1, or more for light
fn read(format: Format, pixel: &[u8]) -> Vec4 {
    let color = match format.planes[0].texture {
        TextureFormat::Rgb10a2Unorm => {
            let bits = u32::from_le_bytes([pixel[0], pixel[1], pixel[2], pixel[3]]);
            let part = |shift: u32| ((bits >> shift) & 1023) as f32 / 1023.0;
            Vec4::new(part(0), part(10), part(20), (bits >> 30) as f32 / 3.0)
        }
        TextureFormat::Rgba16Float => {
            let part = |i: usize| match f16::from_le_bytes([pixel[i * 2], pixel[i * 2 + 1]]) {
                v if v.is_finite() => v.to_f32(),
                _ => 0.0,
            };
            Vec4::new(part(0), part(1), part(2), part(3))
        }
        texture => {
            let all = [pixel[0], pixel[1], pixel[2], pixel[3]].map(|v| v as f32 / 255.0);
            match texture {
                TextureFormat::Bgra8Unorm => Vec4::new(all[2], all[1], all[0], all[3]),
                _ => Vec4::from(all),
            }
        }
    };
    if format.swap { color.zyxw() } else { color }
}

fn colors(format: Format, toning: &Toning, data: &[u8], into: &mut [[u8; 4]]) {
    let plane = format.planes[0];
    let is_opaque = format.model == Model::Rgbx;
    let is_bgra = plane.texture == TextureFormat::Bgra8Unorm;
    let has_bytes = is_bgra || plane.texture == TextureFormat::Rgba8Unorm;
    let pixels = data.chunks_exact(plane.bytes_per_pixel as usize).zip(into);
    for (pixel, out) in pixels {
        // Nearly all pictures are like this, with millions of pixels.
        if has_bytes && toning.curve == 0 && (is_opaque || pixel[3] == 255) {
            *out = match is_bgra {
                true => [pixel[2], pixel[1], pixel[0], 255],
                false => [pixel[0], pixel[1], pixel[2], 255],
            };
            continue;
        }
        let color = read(format, pixel);
        *out = match (toning.curve, is_opaque) {
            (0, true) => rgba(color.truncate(), 1.0),
            (0, false) => {
                // Some draw light that covers less than it adds.
                let alpha = color.max_element().clamp(0.0, 1.0);
                rgba(color.truncate() / alpha.max(f32::MIN_POSITIVE), alpha)
            }
            (_, is_opaque) => {
                let alpha = if is_opaque {
                    1.0
                } else {
                    color.w.clamp(0.0, 1.0)
                };
                let straight = color.truncate() / alpha.max(f32::MIN_POSITIVE);
                rgba(toning.shown(straight), alpha)
            }
        };
    }
}

fn rgba(color: Vec3, alpha: f32) -> [u8; 4] {
    if alpha <= 0.0 {
        return [0; 4];
    }
    [byte(color.x), byte(color.y), byte(color.z), byte(alpha)]
}

/// A row of a video. Each color is for two pixels, without anything between them.
fn video(conversion: &Conversion, planes: &[Vec<u8>], y: u32, into: &mut [[u8; 4]]) {
    let format = conversion.format;
    let is_wide = format.is_rare();
    let part = |plane: usize, x: usize, which: usize| {
        let of = &format.planes[plane];
        let (x, y) = (x / of.step as usize, (y / of.step) as usize);
        let at = y * row_of(of, conversion.size) + x * of.bytes_per_pixel as usize;
        let data = &planes[plane][at..];
        match is_wide {
            true => u16::from_le_bytes([data[which * 2], data[which * 2 + 1]]) as f32 / 65535.0,
            false => data[which] as f32 / 255.0,
        }
    };
    for (x, out) in into.iter_mut().enumerate() {
        let v = match format.model {
            Model::Yuv3 => part(2, x, 0),
            _ => part(1, x, 1),
        };
        let color = conversion.colors * Vec4::new(part(0, x, 0), part(1, x, 0), v, 1.0);
        let color = color.truncate();
        *out = match conversion.toning.curve {
            0 => rgba(color, 1.0),
            _ => rgba(conversion.toning.shown(color), 1.0),
        };
    }
}
