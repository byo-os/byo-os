//! Pictures from files that say in an ICC profile which colors they mean.

use std::io::Cursor;

use bevy::asset::RenderAssetUsages;
use bevy::image::Image;
use bevy::math::Vec3;
use bevy::render::render_resource::{TextureDimension, TextureFormat};
use half::f16;
use image::ImageDecoder;
use image::codecs::png::PngDecoder;
use moxcms::{ColorProfile, DataColorSpace, Layout, TransformF32BitExecutor};

use super::color::from_display_p3;

/// The same picture as light, if it has other colors than those of sRGB. `file` is the PNG that it is from.
pub fn as_light(file: &[u8], picture: &Image) -> Option<Image> {
    let mut decoder = PngDecoder::new(Cursor::new(file)).ok()?;
    let profile = decoder.icc_profile().ok()??;
    let profile = ColorProfile::new_from_slice(&profile).ok()?;
    if profile.color_space != DataColorSpace::Rgb {
        return None;
    }
    // It has nearly all colors that screens do. What is beyond is as close as it gets.
    let p3 = ColorProfile::new_display_p3();
    let transform = profile
        .create_transform_f32(Layout::Rgba, &p3, Layout::Rgba, Default::default())
        .ok()?;
    if is_srgb(&*transform)? {
        return None;
    }
    let format = picture.texture_descriptor.format;
    let pixels = picture.data.as_ref()?;
    if format != TextureFormat::Rgba8UnormSrgb || picture.width() == 0 {
        return None;
    }
    let mut data = Vec::with_capacity(pixels.len() * 2);
    let mut light = vec![0.0; picture.width() as usize * 4];
    for row in pixels.chunks_exact(light.len()) {
        let row: Vec<f32> = row.iter().map(|v| f32::from(*v) / 255.0).collect();
        transform.transform(&row, &mut light).ok()?;
        for (pixel, old) in light.as_chunks::<4>().0.iter().zip(row.as_chunks::<4>().0) {
            let color = from_display_p3(Vec3::new(pixel[0], pixel[1], pixel[2]));
            let all = [color.x, color.y, color.z, old[3]];
            data.extend(all.map(|v| f16::from_f32(v).to_le_bytes()).as_flattened());
        }
    }
    let size = picture.texture_descriptor.size;
    let (kind, usage) = (TextureDimension::D2, RenderAssetUsages::RENDER_WORLD);
    let is_whole = data.len() == pixels.len() * 2;
    is_whole.then(|| Image::new(size, kind, data, TextureFormat::Rgba16Float, usage))
}

/// Whether its colors are those that everything is in anyway
fn is_srgb(transform: &TransformF32BitExecutor) -> Option<bool> {
    let colors = [Vec3::X, Vec3::Y, Vec3::Z, Vec3::splat(0.5)];
    let from: Vec<f32> = colors.iter().flat_map(|c| [c.x, c.y, c.z, 1.0]).collect();
    let mut to = vec![0.0; from.len()];
    transform.transform(&from, &mut to).ok()?;
    let mut all = colors.iter().zip(to.as_chunks::<4>().0);
    Some(all.all(|(color, new)| {
        let new = from_display_p3(Vec3::new(new[0], new[1], new[2]));
        (new - super::color::decode(*color)).abs().max_element() < 0.02
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::ImageEncoder;
    use image::codecs::png::PngEncoder;

    /// One red and one white pixel
    fn png(profile: Option<ColorProfile>) -> (Vec<u8>, Image) {
        let pixels = vec![255, 0, 0, 255, 255, 255, 255, 128];
        let mut file = Vec::new();
        let mut encoder = PngEncoder::new(&mut file);
        if let Some(profile) = profile {
            encoder.set_icc_profile(profile.encode().unwrap()).unwrap();
        }
        let kind = image::ExtendedColorType::Rgba8;
        encoder.write_image(&pixels, 2, 1, kind).unwrap();
        let size = bevy::render::render_resource::Extent3d {
            width: 2,
            height: 1,
            depth_or_array_layers: 1,
        };
        let (kind, usage) = (TextureDimension::D2, RenderAssetUsages::RENDER_WORLD);
        let format = TextureFormat::Rgba8UnormSrgb;
        (file, Image::new(size, kind, pixels, format, usage))
    }

    #[test]
    fn only_other_colors_are_converted() {
        for profile in [None, Some(ColorProfile::new_srgb())] {
            let (file, image) = png(profile);
            assert!(as_light(&file, &image).is_none());
        }
        let (file, image) = png(Some(ColorProfile::new_display_p3()));
        let light = as_light(&file, &image).unwrap();
        let data = light.data.unwrap();
        let numbers = data.as_chunks::<2>().0;
        let numbers: Vec<f32> = numbers
            .iter()
            .map(|b| f16::from_le_bytes(*b).to_f32())
            .collect();
        let expected = [1.225, -0.042, -0.02, 1.0, 1.0, 1.0, 1.0, 0.502];
        for (number, expected) in numbers.iter().zip(expected) {
            assert!((number - expected).abs() < 0.02, "{numbers:?}");
        }
    }
}
