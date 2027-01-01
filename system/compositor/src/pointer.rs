//! The picture of the mouse pointer. The system draws it on the screen, so we only need one for
//! pictures of the screen.

use bevy::prelude::*;
use bevy::window::{CursorIcon, CustomCursor, SystemCursorIcon};
use byo_raster::IRect;

/// What the pointer looks like.
pub struct Pointer {
    pub size: UVec2,
    /// The pixel that points at something.
    pub hotspot: UVec2,
    /// Red, green, blue and alpha, by which the others were multiplied.
    pub pixels: Vec<u8>,
}

impl Pointer {
    pub fn of(icon: &CursorIcon, images: &Assets<Image>, scale: f32) -> Option<Self> {
        match icon {
            CursorIcon::System(icon) => of_theme(icon, scale),
            CursorIcon::Custom(CustomCursor::Image(custom)) => {
                let image = images.get(&custom.handle)?;
                let mut pixels = image.data.clone()?;
                for pixel in pixels.as_chunks_mut::<4>().0 {
                    let alpha = pixel[3];
                    for color in &mut pixel[..3] {
                        *color = part(*color, alpha);
                    }
                }
                let (x, y) = custom.hotspot;
                Some(Self {
                    size: image.size(),
                    hotspot: UVec2::new(x.into(), y.into()),
                    pixels,
                })
            }
            _ => None,
        }
    }

    /// One of ours
    pub fn named(name: &str, scale: f32) -> Option<Self> {
        let picture = byo_pointers::draw(name, scale, &byo_pointers::Look::default(), 0.0)?;
        Some(Self {
            size: UVec2::new(picture.width, picture.height),
            hotspot: picture.hotspot.into(),
            pixels: picture.pixels,
        })
    }

    /// Draw it on a picture that begins at `origin`, and has blue, green, red and another byte.
    pub fn draw(&self, picture: &mut [u8], size: UVec2, origin: UVec2, at: IVec2) {
        let corner = at - self.hotspot.as_ivec2() - origin.as_ivec2();
        for (i, new) in self.pixels.as_chunks::<4>().0.iter().enumerate() {
            let i = i as u32;
            let to = corner + UVec2::new(i % self.size.x, i / self.size.x).as_ivec2();
            if to.cmplt(IVec2::ZERO).any() || to.cmpge(size.as_ivec2()).any() {
                continue;
            }
            let start = (to.y as usize * size.x as usize + to.x as usize) * 4;
            let below = &mut picture[start..start + 3];
            for (below, new_color) in below.iter_mut().zip([new[2], new[1], new[0]]) {
                *below = new_color.saturating_add(part(*below, 255 - new[3]));
            }
        }
    }
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
impl Pointer {
    /// What it covers if it points at `at`
    pub fn rect(&self, at: IVec2) -> IRect {
        let min = at - self.hotspot.as_ivec2();
        let max = min + self.size.as_ivec2();
        IRect::new(min.x, min.y, max.x, max.y)
    }

    /// Draw the part of it that is in a row of pixels, whose first one is at `start`.
    pub fn draw_row(&self, row: &mut [u32], start: IVec2, at: IVec2) {
        let rect = self.rect(at);
        let end = start.x + row.len() as i32;
        if !(rect.y0..rect.y1).contains(&start.y) {
            return;
        }
        let first = (start.y - rect.y0) as usize * self.size.x as usize;
        let own = self.pixels.as_chunks::<4>().0;
        for x in rect.x0.max(start.x)..rect.x1.min(end) {
            let [r, g, b, a] = own[first + (x - rect.x0) as usize];
            let below = &mut row[(x - start.x) as usize];
            let mix = |new: u8, shift: u32| {
                let old = part((*below >> shift) as u8, 255 - a);
                u32::from(new.saturating_add(old)) << shift
            };
            *below = *below & 0xff00_0000 | mix(r, 16) | mix(g, 8) | mix(b, 0);
        }
    }
}

fn part(color: u8, alpha: u8) -> u8 {
    ((color as u32 * alpha as u32 + 127) / 255) as u8
}

/// The name that CSS and newer themes have for it.
#[cfg(target_os = "linux")]
fn name(icon: &SystemCursorIcon) -> String {
    let mut name = String::new();
    for c in format!("{icon:?}").chars() {
        if c.is_uppercase() && !name.is_empty() {
            name.push('-');
        }
        name.extend(c.to_lowercase());
    }
    name
}

#[cfg(target_os = "linux")]
fn of_theme(icon: &SystemCursorIcon, scale: f32) -> Option<Pointer> {
    let theme = std::env::var("XCURSOR_THEME");
    let theme = xcursor::CursorTheme::load(theme.as_deref().unwrap_or("default"));
    let path = [&name(icon), "default", "left_ptr"]
        .into_iter()
        .find_map(|name| theme.load_icon(name))?;
    let size = std::env::var("XCURSOR_SIZE").ok();
    let size = size.and_then(|s| s.parse().ok()).unwrap_or(24.0);
    let size = (size * scale) as i64;
    let images = xcursor::parser::parse_xcursor(&std::fs::read(path).ok()?)?;
    let mut images = images.into_iter();
    let first = images.next()?;
    // The first of those that are as good, as others are for later when it moves.
    let image = images.fold(first, |best, image| {
        let error = |i: &xcursor::parser::Image| (i64::from(i.size) - size).abs();
        if error(&image) < error(&best) {
            image
        } else {
            best
        }
    });
    Some(Pointer {
        size: UVec2::new(image.width, image.height),
        hotspot: UVec2::new(image.xhot, image.yhot),
        pixels: image.pixels_rgba,
    })
}

#[cfg(not(target_os = "linux"))]
fn of_theme(_: &SystemCursorIcon, _: f32) -> Option<Pointer> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_drawn_where_it_points() {
        let pointer = Pointer {
            size: UVec2::new(2, 1),
            hotspot: UVec2::new(1, 0),
            pixels: vec![255, 0, 0, 255, 0, 128, 0, 128],
        };
        let size = UVec2::new(2, 2);
        let mut picture = vec![200; 16];
        pointer.draw(&mut picture, size, UVec2::new(10, 10), IVec2::new(11, 11));
        assert_eq!(picture[..8], [200; 8]);
        assert_eq!(picture[8..], [0, 0, 255, 200, 100, 228, 100, 200]);
        // Only its right half is on it.
        let mut picture = vec![0; 16];
        pointer.draw(&mut picture, size, UVec2::new(10, 10), IVec2::new(10, 10));
        assert_eq!(picture[..8], [0, 128, 0, 0, 0, 0, 0, 0]);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn names_are_those_of_css() {
        assert_eq!(name(&SystemCursorIcon::NwseResize), "nwse-resize");
        assert_eq!(name(&SystemCursorIcon::Text), "text");
    }
}
