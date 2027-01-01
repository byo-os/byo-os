//! The pictures that are drawn, and the numbers of those that are drawn into.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use bevy::asset::AssetId;
use bevy::prelude::*;
use byo_raster::{Mask, Pixmap};
use wgpu_types::TextureFormat;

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
    /// What is in one color, with pixels that are all or nothing, by how wide and high it is
    symbols: HashMap<(AssetId<Image>, UVec2), Option<Symbol>>,
    /// Images that were asked for, but only a GPU has their pixels
    pub missing: HashSet<AssetId<Image>>,
}

/// A symbol such as a magnifying glass, and where it is from the corner of its picture
#[derive(Clone, Debug)]
pub struct Symbol {
    pub mask: Arc<Mask>,
    pub at: IVec2,
    /// As light
    pub color: Vec3,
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
        let missing = &mut self.missing;
        let known = self.converted.entry(image);
        let found = known.or_insert_with(|| {
            let source = images.get(image)?;
            if source.data.is_none() {
                missing.insert(image);
            }
            convert(source)
        });
        found.clone()
    }

    /// Someone else has its pixels now.
    #[cfg(feature = "gpu")]
    pub fn found(&mut self, image: AssetId<Image>, pixels: Pixmap) {
        self.is_other(image);
        let is_opaque = pixels.is_opaque();
        let pixels = Some((Arc::new(pixels), is_opaque));
        self.converted.insert(image, pixels);
    }

    /// A picture in one color as whole pixels, if it is small and has only one. Smooth edges would be dots with few colors.
    pub fn symbol(
        &mut self,
        image: AssetId<Image>,
        images: &Assets<Image>,
        size: UVec2,
    ) -> Option<Symbol> {
        if let Some(known) = self.symbols.get(&(image, size)) {
            return known.clone();
        }
        let (pixels, is_opaque) = self.get(image, images)?;
        let found = (!is_opaque).then(|| symbol(&pixels, size)).flatten();
        self.symbols.insert((image, size), found.clone());
        found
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
        self.symbols.retain(|(of, _), _| *of != image);
    }

    /// Returns its number, if it had one.
    pub fn is_gone(&mut self, image: AssetId<Image>) -> Option<u64> {
        self.is_other(image);
        self.made.remove(&image);
        self.ids.remove(&image)
    }
}

fn symbol(pixels: &Pixmap, size: UVec2) -> Option<Symbol> {
    /// Larger ones are pictures, where strokes don't matter as much.
    const LARGEST: u32 = 64;
    /// How different the colors can be
    const SAME: i32 = 24;
    let own = pixels.size();
    let scale = size.x as f32 / own.x.max(1) as f32;
    let is_as_high = (own.y as f32 * scale - size.y as f32).abs() < 1.0;
    if size.max_element() > LARGEST || own.max_element() > 4 * LARGEST || !is_as_high {
        return None;
    }
    let rows = (0..own.y).flat_map(|y| pixels.row(y));
    let parts = |pixel: u32| {
        let [b, g, r, _] = pixel.to_le_bytes();
        IVec3::new(r.into(), g.into(), b.into())
    };
    let mut seen = rows.clone().filter(|p| **p >> 24 >= 0x80);
    let first = *seen.next()?;
    if seen.any(|p| (parts(*p) - parts(first)).abs().max_element() > SAME) {
        return None;
    }
    let alpha: Vec<u8> = rows.map(|p| (*p >> 24) as u8).collect();
    let drawn = bevy::text::hard::symbol(&alpha, own.x, scale);
    let alpha = drawn.pixels.iter().map(|is_on| u8::from(*is_on) * 255);
    Some(Symbol {
        mask: Arc::new(Mask::Alpha {
            width: drawn.width,
            alpha: alpha.collect(),
        }),
        at: IVec2::new(drawn.left, drawn.top),
        color: byo_raster::decode(first | 0xff00_0000).truncate(),
    })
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
