//! Converts buffers without a GPU, as `convert.wgsl` does it.

use bevy::ecs::entity::EntityHashMap;
use bevy::prelude::*;
use byo_raster::Pixmap;

use super::format::{Format, Model};
use super::{BufferProps, Conversion, Conversions};
use crate::hdr::color::Toning;
use crate::software::pictures::Pictures;

/// What is in the memory of each buffer, as only what is new is read
#[derive(Default)]
pub struct Sources(EntityHashMap<Source>);

struct Source {
    size: UVec2,
    format: Format,
    planes: Vec<Vec<u8>>,
}

/// Convert all that has come since the last time, and tell programs that their memory isn't used any more.
pub fn convert(world: &mut World, sources: &mut Sources, pictures: &mut Pictures) {
    let Some(mut conversions) = world.get_resource_mut::<Conversions>() else {
        return;
    };
    if !conversions.is_waiting() {
        return;
    }
    let new = std::mem::take(&mut *conversions);
    let exists = |buffer: Entity| world.get::<BufferProps>(buffer).is_some();
    sources.0.retain(|buffer, _| exists(*buffer));
    for (release, error) in new.failed {
        release.send(Some(error));
    }
    for conversion in new.new.into_iter().filter(|c| exists(c.buffer)) {
        let release = conversion.release.clone();
        let is_done = conversion.memory.is_none();
        if is_done {
            one(conversion, sources, pictures);
        }
        if let Some(release) = release {
            release.send((!is_done).then(|| "there is no GPU".into()));
        }
    }
}

fn one(new: Conversion, sources: &mut Sources, pictures: &mut Pictures) {
    let source = sources.0.entry(new.buffer).or_insert_with(|| Source {
        size: UVec2::ZERO,
        format: new.format,
        planes: Vec::new(),
    });
    let is_other = (source.size, source.format) != (new.size, new.format);
    if is_other {
        (source.size, source.format) = (new.size, new.format);
        let planes = new.format.planes.iter();
        let length = |size: UVec2, bytes: u32| (size.element_product() * bytes) as usize;
        let planes = planes.map(|p| vec![0; length(p.size(new.size), p.bytes_per_pixel)]);
        source.planes = planes.collect();
    }
    let mut rows = (new.size.y, 0);
    for upload in &new.uploads {
        let plane = new.format.planes[upload.plane];
        let row = (plane.size(new.size).x * plane.bytes_per_pixel) as usize;
        let start = upload.first_row as usize * row;
        let to = source.planes[upload.plane].get_mut(start..start + upload.data.len());
        if let Some(to) = to {
            to.copy_from_slice(&upload.data);
        }
        rows.0 = rows.0.min(upload.first_row * plane.step);
        rows.1 = rows.1.max((upload.first_row + upload.rows) * plane.step);
    }
    let image = new.image.id();
    let old = pictures
        .made(image)
        .filter(|(old, _)| !is_other && !new.uploads.is_empty() && old.size() == new.size);
    let (mut pixels, rows) = match old {
        Some((old, _)) => ((**old).clone(), rows.0..rows.1.min(new.size.y)),
        None => (Pixmap::new(new.size), 0..new.size.y),
    };
    let picture = Converter {
        source,
        colors: new.colors,
        toning: new.toning,
        tables: tables(new.colors),
    };
    for y in rows {
        picture.row(y, pixels.row_mut(y));
    }
    let is_opaque = new.format.model != Model::Rgba || pixels.is_opaque();
    pictures.make(image, pixels, is_opaque);
}

/// What each value of Y, U and V adds to red, green and blue, in 1/65536 of a step
type Tables = [[[i32; 3]; 256]; 3];

fn tables(colors: Mat4) -> Box<Tables> {
    let mut tables = Box::new([[[0; 3]; 256]; 3]);
    for (i, table) in tables.iter_mut().enumerate() {
        for (v, parts) in table.iter_mut().enumerate() {
            let part = colors.col(i) * (v as f32 / 255.0);
            // What is always added is with Y, as is half a step to round.
            let always = if i == 0 {
                colors.w_axis + 0.5 / 255.0
            } else {
                Vec4::ZERO
            };
            let sum = (part + always) * 255.0 * 65536.0;
            *parts = [sum.x as i32, sum.y as i32, sum.z as i32];
        }
    }
    tables
}

struct Converter<'a> {
    source: &'a Source,
    colors: Mat4,
    toning: Toning,
    tables: Box<Tables>,
}

fn pack(color: Vec4) -> u32 {
    let [r, g, b, a] = (color.clamp(Vec4::ZERO, Vec4::ONE) * 255.0 + 0.5).to_array();
    u32::from_le_bytes([b as u8, g as u8, r as u8, a as u8])
}

impl Converter<'_> {
    fn row(&self, y: u32, to: &mut [u32]) {
        let source = self.source;
        let plane = |i: usize, y: u32| -> &[u8] {
            let plane = source.format.planes[i];
            let row = (plane.size(source.size).x * plane.bytes_per_pixel) as usize;
            let start = (y / plane.step) as usize * row;
            source.planes[i].get(start..start + row).unwrap_or_default()
        };
        let first = plane(0, y);
        let bytes = source.format.planes[0].bytes_per_pixel;
        if matches!(source.format.model, Model::Yuv2 | Model::Yuv3) {
            self.yuv(first, bytes as usize, |i| plane(i, y), to);
            return;
        }
        let is_opaque = source.format.model == Model::Rgbx;
        let is_plain = self.toning.curve == 0;
        use bevy::render::render_resource::TextureFormat;
        match source.format.planes[0].texture {
            TextureFormat::Bgra8Unorm | TextureFormat::Rgba8Unorm if is_plain => {
                let is_rgb = source.format.planes[0].texture == TextureFormat::Rgba8Unorm;
                for (to, p) in to.iter_mut().zip(first.as_chunks::<4>().0) {
                    let p = match is_rgb {
                        true => [p[2], p[1], p[0], p[3]],
                        false => *p,
                    };
                    let pixel = u32::from_le_bytes(p);
                    *to = match (is_opaque, p[3]) {
                        (true, _) => pixel | 0xff00_0000,
                        (false, 255) => pixel,
                        _ => straight(p),
                    };
                }
            }
            format => {
                let pixels = first.chunks_exact(bytes as usize);
                for (to, p) in to.iter_mut().zip(pixels) {
                    let mut color = match format {
                        TextureFormat::Rgba16Float => {
                            let all = p.as_chunks::<2>().0;
                            Vec4::from_array(
                                [0, 1, 2, 3].map(|i| half::f16::from_le_bytes(all[i]).to_f32()),
                            )
                        }
                        TextureFormat::Rgb10a2Unorm => {
                            let all = u32::from_le_bytes([p[0], p[1], p[2], p[3]]);
                            let part = |at: u32| ((all >> at) & 1023) as f32 / 1023.0;
                            Vec4::new(part(0), part(10), part(20), (all >> 30) as f32 / 3.0)
                        }
                        TextureFormat::Bgra8Unorm => {
                            Vec4::from_array([2, 1, 0, 3].map(|i| f32::from(p[i]) / 255.0))
                        }
                        _ => Vec4::from_array([0, 1, 2, 3].map(|i| f32::from(p[i]) / 255.0)),
                    };
                    if source.format.swap {
                        color = color.zyxw();
                    }
                    *to = self.shown(color, is_opaque);
                }
            }
        }
    }

    fn yuv<'b>(
        &self,
        first: &[u8],
        bytes: usize,
        plane: impl Fn(usize) -> &'b [u8],
        to: &mut [u32],
    ) {
        // Of two bytes, the second one is enough.
        let high = bytes - 1;
        let is_apart = self.source.format.model == Model::Yuv3;
        let (u, v) = (plane(1), if is_apart { plane(2) } else { &[] });
        for (x, to) in to.iter_mut().enumerate() {
            let value =
                |plane: &[u8], at: usize| usize::from(plane.get(at).copied().unwrap_or(128));
            let y = value(first, x * bytes + high);
            let at = x / 2;
            let (u, v) = match is_apart {
                true => (value(u, at), value(v, at)),
                false => (
                    value(u, at * 2 * bytes + high),
                    value(u, (at * 2 + 1) * bytes + high),
                ),
            };
            if self.toning.curve != 0 {
                let yuv = Vec3::new(y as f32, u as f32, v as f32) / 255.0;
                let color = self.colors * yuv.extend(1.0);
                *to = self.shown(
                    color.truncate().clamp(Vec3::ZERO, Vec3::ONE).extend(1.0),
                    true,
                );
                continue;
            }
            let t = &self.tables;
            let part =
                |i: usize| ((t[0][y][i] + t[1][u][i] + t[2][v][i]) >> 16).clamp(0, 255) as u8;
            *to = u32::from_le_bytes([part(2), part(1), part(0), 255]);
        }
    }

    /// As in `fragment`
    fn shown(&self, color: Vec4, is_opaque: bool) -> u32 {
        let t = &self.toning;
        let alpha = if is_opaque {
            1.0
        } else {
            color.w.clamp(0.0, 1.0)
        };
        if t.curve == 0 {
            if is_opaque {
                return pack(color.with_w(1.0));
            }
            let alpha = color.max_element().clamp(0.0, 1.0);
            return match alpha > 0.0 {
                true => pack((color.truncate() / alpha).extend(alpha)),
                false => 0,
            };
        }
        if alpha <= 0.0 {
            return 0;
        }
        let straight = color.truncate() / alpha;
        let straight = match t.curve {
            4 => straight,
            _ => straight.clamp(Vec3::ZERO, Vec3::ONE),
        };
        let light = self.toned(self.light(straight));
        let light = light.clamp(Vec3::ZERO, Vec3::ONE);
        byo_raster::encode(light.extend(alpha))
    }

    fn light(&self, color: Vec3) -> Vec3 {
        let t = &self.toning;
        let mut light = match t.curve {
            1 => color.map(byo_raster::from_srgb),
            2 => color.map(|v| {
                let part = v.powf(1.0 / 78.84375);
                let most = (part - 0.835_937_5).max(0.0);
                (most / (18.851_563 - 18.6875 * part)).powf(1.0 / 0.159_301_76)
            }),
            3 => color.map(|v| match v <= 0.5 {
                true => v * v / 3.0,
                false => (((v - 0.559_910_7) / 0.178_832_77).exp() + 0.284_668_9) / 12.0,
            }),
            _ => color,
        };
        if t.curve == 3 {
            let seen = light.dot(Vec3::new(0.2627, 0.678, 0.0593));
            light *= seen.max(0.000_001).powf(t.gamma - 1.0);
        }
        (t.primaries * (light * t.light).extend(1.0)).truncate()
    }

    fn toned(&self, color: Vec3) -> Vec3 {
        let t = &self.toning;
        let high = color.max_element();
        let knee = t.limit * 0.5;
        if t.peak <= t.limit || high <= knee {
            return color;
        }
        let at = (high - knee) / (t.limit - knee);
        let end = (t.peak - knee) / (t.limit - knee);
        let part = (at * (1.0 + at / (end * end)) / (1.0 + at)).min(1.0);
        color * (knee + (t.limit - knee) * part) / high
    }
}

/// Colors that aren't multiplied by alpha any more
fn straight([b, g, r, a]: [u8; 4]) -> u32 {
    // See the shader about colors that are more than they cover.
    let alpha = u32::from(a.max(r).max(g).max(b));
    if alpha == 0 {
        return 0;
    }
    let part = |v: u8| ((u32::from(v) * 255 + alpha / 2) / alpha) as u8;
    u32::from_le_bytes([part(b), part(g), part(r), alpha as u8])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hdr::Limit;
    use bevy::asset::AssetId;

    fn shown(format: &str, color: &str, planes: &[&[u8]]) -> u32 {
        let size = UVec2::splat(2);
        let format = Format::parse(format).unwrap();
        let props = BufferProps {
            color: Some(color.into()),
            color_matrix: Some("bt709".into()),
            ..default()
        };
        let uploads = planes
            .iter()
            .enumerate()
            .map(|(plane, data)| super::super::Upload {
                plane,
                first_row: 0,
                rows: 2 / format.planes[plane].step,
                data: data.to_vec(),
            });
        let new = Conversion {
            buffer: Entity::from_raw_u32(1).unwrap(),
            image: Handle::default(),
            size,
            format,
            uploads: uploads.collect(),
            memory: None,
            release: None,
            colors: props.yuv_to_rgb(size, &format),
            toning: props.toning(Limit::default()),
            is_light: false,
        };
        let mut pictures = Pictures::default();
        one(new, &mut Sources::default(), &mut pictures);
        let (pixels, _) = pictures.made(AssetId::default()).unwrap();
        assert!(pixels.pixels.iter().all(|p| *p == pixels.pixels[0]));
        pixels.pixels[0]
    }

    #[test]
    fn all_formats_are_the_same_colors() {
        let four = |p: [u8; 4]| p.repeat(4);
        assert_eq!(
            shown("xrgb8888", "srgb", &[&four([1, 2, 3, 0])]),
            0xff03_0201
        );
        assert_eq!(
            shown("abgr8888", "srgb", &[&four([64, 0, 0, 128])]),
            0x8080_0000
        );
        assert_eq!(shown("argb8888", "srgb", &[&four([0, 0, 0, 0])]), 0);
        // Limited range: 235 is white, and 16 black.
        assert_eq!(
            shown("nv12", "srgb", &[&[235; 4], &[128, 128]]),
            0xffff_ffff
        );
        assert_eq!(
            shown("yuv420", "srgb", &[&[16; 4], &[128], &[128]]),
            0xff00_0000
        );
        let white = ((3_u32 << 30) | (1 << 30) - 1).to_le_bytes();
        assert_eq!(shown("argb2101010", "srgb", &[&four(white)]), 0xffff_ffff);
        // White stays white in other colors.
        assert_eq!(
            shown("xrgb8888", "display-p3", &[&four([255; 4])]),
            0xffff_ffff
        );
        let gray = shown("xrgb8888", "display-p3", &[&four([100; 4])]);
        assert_eq!(gray & 0xff, 100);
    }
}
