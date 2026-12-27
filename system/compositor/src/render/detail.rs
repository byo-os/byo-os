//! How many pixels a [group](super::group) is drawn with.
//!
//! What is drawn smaller than it is would only get a few pixels of its text and pictures, and look
//! jagged. So it is drawn at its natural size, and then every pixel becomes the average of those
//! that it covers (`reduce.wgsl`). As the natural size stays the same while something shrinks, its
//! texture does, too, and nothing jumps.

use bevy::prelude::*;

use super::layer::MAX_TEXTURE_SIZE;

/// Textures are a multiple of this in size, so that they don't change with every
/// frame of a transition.
pub const TEXTURE_STEP: f32 = 64.0;

/// The same for those that are reduced afterwards, which are larger.
const LARGE_STEP: f32 = 128.0;

/// So many steps may be too much before a texture gets smaller.
const SPARE_STEPS: f32 = 2.0;

/// What is hardly smaller than it is looks fine as it is.
const SMALL: f32 = 0.75;

/// Of something this small, half of the natural size is enough, as many pixels become one anyway.
/// These are windows in the dock, which are always there.
const TINY: f32 = 0.2;

/// The most pixels per pixel of the window, in each direction
const MAX_DENSITY: f32 = 16.0;

/// As many pixels as all reduced groups together may have, which is about two screens in 4K. Each
/// takes 12 bytes, or 20 with HDR.
const MAX_PIXELS: f32 = 16_777_216.0;

/// The pixels of a texture that shows a part of the window
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Raster {
    /// Where the first one is, in physical pixels of the window
    pub min: Vec2,
    pub size: UVec2,
    /// How many there are for one of the window, in each direction
    pub density: f32,
}

impl Default for Raster {
    /// That of the window itself, wherever it ends
    fn default() -> Self {
        Self {
            min: Vec2::ZERO,
            size: UVec2::ZERO,
            density: 1.0,
        }
    }
}

impl Raster {
    /// What it shows, in physical pixels of the window
    pub fn region(&self) -> Rect {
        Rect::from_corners(self.min, self.min + self.size.as_vec2() / self.density)
    }

    /// Something of the window in pixels of the texture
    pub fn local(&self, rect: Rect) -> Rect {
        Rect::from_corners(
            (rect.min - self.min) * self.density,
            (rect.max - self.min) * self.density,
        )
    }

    /// One that covers `rect`, whose pixels are some of these. Its size can be divided by `step`.
    pub fn part(&self, rect: Rect, step: f32) -> Self {
        let min = match self.density {
            1.0 => rect.min.floor(),
            density => self.min + ((rect.min - self.min) * density).floor() / density,
        };
        let unit = TEXTURE_STEP.max(step);
        let size = ((rect.max - min) * self.density / unit).ceil() * unit;
        let size = size.clamp(Vec2::splat(unit), Vec2::splat(MAX_TEXTURE_SIZE as f32));
        Self {
            min,
            size: size.as_uvec2(),
            density: self.density,
        }
    }

    /// One that covers `rect` with this density, to be reduced. `corner` is one of what is in it,
    /// and `scale` how large that is drawn. Pixels are in the middle of those of its natural size,
    /// so that text is sharp and doesn't flicker when it moves. It keeps its old size if that is
    /// about right.
    pub fn large(rect: Rect, corner: Vec2, scale: f32, density: f32, old: UVec2) -> Self {
        let corner = corner - (0.5 - 0.5 * density * scale).max(0.0) / density;
        let min = corner - ((corner - rect.min) * density).ceil() / density;
        let needed = (rect.max - min) * density;
        let size = |needed: f32, old: u32| {
            let most = MAX_TEXTURE_SIZE as f32;
            let new = ((needed / LARGE_STEP).ceil() * LARGE_STEP).clamp(LARGE_STEP, most);
            let old = old as f32;
            let is_right = old >= needed.min(most) && old <= new + SPARE_STEPS * LARGE_STEP;
            if is_right && old >= 1.0 { old } else { new }
        };
        Self {
            min,
            size: UVec2::new(size(needed.x, old.x) as u32, size(needed.y, old.y) as u32),
            density,
        }
    }
}

/// On the camera of a group: what it draws, and what of that ends up in the texture of the group. The
/// main camera has one if it draws with more pixels than the display has, see [`crate::scale`].
#[derive(Component, Clone, Copy, Debug, Default, PartialEq)]
pub struct Drawing {
    pub drawn: Raster,
    pub image: Raster,
}

impl Drawing {
    /// How to get from one to the other, if they differ: where the first pixel begins, and how
    /// many become one.
    pub fn reduction(&self) -> Option<(Vec2, f32)> {
        let is_reduced = self.drawn.density != self.image.density;
        is_reduced.then(|| {
            let offset = (self.image.min - self.drawn.min) * self.drawn.density;
            (offset, self.drawn.density / self.image.density)
        })
    }
}

/// How large something is drawn, compared to its natural size
pub fn scale_of(transform: Mat2) -> f32 {
    transform.determinant().abs().sqrt()
}

/// Whether something of this scale has to be drawn larger, and so into a picture of its own
pub fn is_small(scale: Vec2) -> bool {
    let scale = scale.x.abs().max(scale.y.abs());
    scale > 0.0 && scale < SMALL
}

/// How many pixels something gets for one of the window, in each direction, if there are enough
fn wanted(scale: f32) -> f32 {
    match scale {
        s if !s.is_finite() || s >= SMALL || s <= 0.0 => 1.0,
        s if s < TINY => (0.5 / s).min(MAX_DENSITY),
        s => 1.0 / s,
    }
}

/// How many pixels something would like to have that covers `size` in the window
pub fn wanted_pixels(scale: f32, size: Vec2) -> f32 {
    match wanted(scale) {
        1.0 => 0.0,
        density => (size * density).element_product(),
    }
}

/// What everyone has to make do with, if all together want that many. It only changes in large
/// steps, as each means new textures.
pub fn share(pixels: f32) -> f32 {
    let mut share = 1.0;
    while pixels * share * share > MAX_PIXELS && share > 0.01 {
        share *= std::f32::consts::FRAC_1_SQRT_2;
    }
    share
}

/// The density to draw something with that covers `size` in the window, and is put into something
/// of the density `around`.
pub fn density(scale: f32, size: Vec2, share: f32, around: f32) -> f32 {
    let most = (MAX_TEXTURE_SIZE as f32 - LARGE_STEP) / size.max_element().max(1.0);
    let density = (wanted(scale) * share).min(most);
    // This is also so for what is in something that is reduced, which is done once then.
    if density * SMALL <= around {
        around
    } else {
        density
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: Vec2 = Vec2::new(1400.0, 900.0);

    fn density_at(scale: f32) -> f32 {
        density(scale, SIZE * scale, 1.0, 1.0)
    }

    #[test]
    fn only_what_is_small_gets_more_pixels() {
        for scale in [1.0, 2.0, 0.9, 0.75, 0.0, f32::NAN, f32::INFINITY] {
            assert_eq!(density_at(scale), 1.0, "{scale}");
            assert_eq!(wanted_pixels(scale, SIZE), 0.0, "{scale}");
        }
        assert_eq!(density_at(0.5), 2.0);
        assert_eq!(density_at(0.25), 4.0);
        assert_eq!(density_at(0.1), 5.0);
        assert_eq!(density_at(0.001), MAX_DENSITY);
        // Never more than at its natural size
        for scale in (1..75).map(|s| s as f32 / 100.0) {
            assert!(density_at(scale) * scale <= 1.0001, "{scale}");
        }
    }

    #[test]
    fn scales_come_from_the_transform() {
        assert_eq!(scale_of(Mat2::IDENTITY), 1.0);
        let turned = Mat2::from_scale_angle(Vec2::splat(0.5), 1.0);
        assert!((scale_of(turned) - 0.5).abs() < 1e-5);
        let flipped = Mat2::from_diagonal(Vec2::new(-0.5, 0.5));
        assert_eq!(scale_of(flipped), 0.5);
        assert_eq!(scale_of(Mat2::ZERO), 0.0);
    }

    #[test]
    fn many_windows_share_the_pixels() {
        assert_eq!(share(0.0), 1.0);
        assert_eq!(share(MAX_PIXELS), 1.0);
        let half = share(3.9 * MAX_PIXELS);
        assert!((half - 0.5).abs() < 1e-5);
        for pixels in [1.1, 2.5, 30.0, 500.0].map(|p| p * MAX_PIXELS) {
            assert!(pixels * share(pixels).powi(2) <= MAX_PIXELS);
        }
        assert!(share(f32::INFINITY) > 0.0);
        // It isn't worth it for a few more pixels.
        assert_eq!(density(0.7, SIZE, 0.7, 1.0), 1.0);
    }

    #[test]
    fn what_is_inside_is_reduced_once() {
        let around = density_at(0.4);
        assert_eq!(density(0.4, SIZE * 0.1, 1.0, around), around);
        // Unless it is even smaller
        assert_eq!(density(0.2, SIZE * 0.1, 1.0, around), 5.0);
        // Something that isn't small in something that is
        assert_eq!(density(1.0, SIZE * 0.1, 1.0, around), around);
    }

    #[test]
    fn textures_fit_on_every_gpu() {
        let size = Vec2::new(3000.0, 100.0);
        let density = density(0.3, size, 1.0, 1.0);
        assert!(density > 2.0);
        let rect = Rect::from_corners(Vec2::splat(0.3), size + 0.3);
        let large = Raster::large(rect, rect.min, 0.3, density, UVec2::ZERO);
        assert!(large.size.x <= MAX_TEXTURE_SIZE);
        assert!(large.region().max.x >= rect.max.x);
    }

    #[test]
    fn regions_cover_whole_pixels() {
        let part = Raster::default().part(Rect::new(10.5, 20.2, 90.0, 60.0), 1.0);
        assert_eq!(part.region(), Rect::new(10.0, 20.0, 138.0, 84.0));
        assert_eq!(part.size, UVec2::new(128, 64));
    }

    #[test]
    fn parts_have_the_same_pixels() {
        let outer = Raster {
            min: Vec2::new(10.3, 20.7),
            size: UVec2::splat(1024),
            density: 3.7,
        };
        let rect = Rect::new(30.1, 40.9, 90.0, 60.0);
        for step in [1.0, 8.0] {
            let part = outer.part(rect, step);
            let at = outer.local(part.region());
            assert!((at.min - at.min.round()).abs().max_element() < 1e-3);
            assert!((at.size() - part.size.as_vec2()).abs().max_element() < 1e-3);
            assert_eq!(part.size % 64, UVec2::ZERO);
            let region = part.region();
            assert!(region.contains(rect.min) && region.contains(rect.max));
        }
    }

    #[test]
    fn shrinking_keeps_the_texture() {
        let mut old = UVec2::ZERO;
        let mut sizes = Vec::new();
        for i in 0..100 {
            let scale = 0.74 - i as f32 * 0.005;
            let center = Vec2::new(900.0, 500.0 + i as f32 * 3.3);
            let rect = Rect::from_center_size(center, SIZE * scale);
            let large = Raster::large(rect, rect.min, scale, density_at(scale), old);
            let region = large.region().inflate(1e-3);
            assert!(region.contains(rect.min) && region.contains(rect.max));
            old = large.size;
            sizes.push(old);
        }
        sizes.dedup();
        assert_eq!(sizes, [UVec2::new(1408, 1024)]);
        // It is much smaller then.
        let rect = Rect::from_center_size(SIZE, SIZE * 0.1);
        let large = Raster::large(rect, rect.min, 0.1, density_at(0.1), old);
        assert_eq!(large.size, UVec2::new(768, 512));
    }

    #[test]
    fn text_is_sharp_before_it_is_reduced() {
        let corner = Vec2::new(103.37, 77.21);
        let shadow = Rect::from_corners(corner - 9.13, corner + 200.0);
        // Where the middle of a pixel is in natural ones, from the corner
        for density in [4.0, 2.0] {
            let large = Raster::large(shadow, corner, 0.25, density, UVec2::ZERO);
            let middle = large.min + 0.5 / density;
            let at = (middle - corner) / 0.25 - 0.5;
            assert!((at - at.round()).abs().max_element() < 1e-2, "{at}");
            assert!(large.min.cmple(shadow.min).all());
        }
    }

    #[test]
    fn reductions_know_where_pixels_are() {
        let mut drawing = Drawing::default();
        assert_eq!(drawing.reduction(), None);
        drawing.drawn = Raster {
            min: Vec2::new(9.5, 20.0),
            size: UVec2::splat(512),
            density: 4.0,
        };
        drawing.image.min = Vec2::new(9.0, 20.0);
        assert_eq!(drawing.reduction(), Some((Vec2::new(-2.0, 0.0), 4.0)));
        drawing.image.density = 4.0;
        assert_eq!(drawing.reduction(), None);
    }
}
