//! The pictures that are drawn, and the numbers of those that are drawn into.

use std::collections::HashMap;
use std::sync::Arc;

use bevy::asset::AssetId;
use bevy::prelude::*;
use bevy::render::render_resource::TextureFormat;
use byo_raster::Pixmap;

/// The pixels of something, whose colors aren't multiplied by alpha, and whether one can't see through it anywhere
pub type Pixels = (Arc<Pixmap>, bool);

#[derive(Default)]
pub struct Pictures {
    ids: HashMap<AssetId<Image>, u64>,
    last: u64,
    /// As they are in the memory of their image, in the format that is used here
    converted: HashMap<AssetId<Image>, Option<Pixels>>,
    /// What was made here, such as the frames of a buffer. Their images have no pixels.
    made: HashMap<AssetId<Image>, Pixels>,
}

impl Pictures {
    /// The number of a picture, which is the same as long as it is there
    pub fn id(&mut self, image: AssetId<Image>) -> u64 {
        *self.ids.entry(image).or_insert_with(|| {
            self.last += 1;
            self.last
        })
    }

    pub fn known(&self, image: AssetId<Image>) -> Option<u64> {
        self.ids.get(&image).copied()
    }

    pub fn get(&mut self, image: AssetId<Image>, images: &Assets<Image>) -> Option<Pixels> {
        if let Some(made) = self.made.get(&image) {
            return Some(made.clone());
        }
        let known = self.converted.entry(image);
        known.or_insert_with(|| convert(images.get(image)?)).clone()
    }

    pub fn made(&self, image: AssetId<Image>) -> Option<&Pixels> {
        self.made.get(&image)
    }

    pub fn make(&mut self, image: AssetId<Image>, pixels: Pixmap, is_opaque: bool) {
        self.made.insert(image, (Arc::new(pixels), is_opaque));
    }

    /// Its image has other pixels now.
    pub fn is_other(&mut self, image: AssetId<Image>) {
        self.converted.remove(&image);
    }

    /// Returns its number, if it had one.
    pub fn is_gone(&mut self, image: AssetId<Image>) -> Option<u64> {
        self.converted.remove(&image);
        self.made.remove(&image);
        self.ids.remove(&image)
    }
}

fn convert(image: &Image) -> Option<Pixels> {
    let data = image.data.as_ref()?;
    let size = image.size();
    let count = size.element_product() as usize;
    let of = |order: [usize; 4]| -> Option<Vec<u32>> {
        let all = data.as_chunks::<4>().0.get(..count)?;
        let all = all.iter().map(|p| u32::from_le_bytes(order.map(|i| p[i])));
        Some(all.collect())
    };
    let pixels = match image.texture_descriptor.format {
        TextureFormat::Rgba8UnormSrgb | TextureFormat::Rgba8Unorm => of([2, 1, 0, 3]),
        TextureFormat::Bgra8UnormSrgb | TextureFormat::Bgra8Unorm => of([0, 1, 2, 3]),
        _ => {
            let all = image.clone().try_into_dynamic().ok()?.to_rgba8();
            let all = all.pixels();
            let all = all.map(|p| u32::from_le_bytes([p.0[2], p.0[1], p.0[0], p.0[3]]));
            Some(all.collect())
        }
    };
    let pixels = Pixmap::from_pixels(size, pixels?);
    let is_opaque = pixels.is_opaque();
    Some((Arc::new(pixels), is_opaque))
}

/// Colors that were multiplied by alpha as light, as they aren't
pub fn unmultiplied(pixel: u32) -> u32 {
    match pixel >> 24 {
        0 => 0,
        255 => pixel,
        _ => {
            let color = byo_raster::decode(pixel);
            byo_raster::encode((color.truncate() / color.w).extend(color.w))
        }
    }
}

/// Red, green, blue and alpha, as others expect it
pub fn bytes(pixels: &[u32]) -> Vec<u8> {
    let bytes = pixels.iter().flat_map(|p| {
        let [b, g, r, a] = p.to_le_bytes();
        [r, g, b, a]
    });
    bytes.collect()
}
