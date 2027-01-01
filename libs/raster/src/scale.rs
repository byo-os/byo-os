//! Makes pictures larger or smaller, first along the rows and then down the columns. That is the same as asking for each
//! pixel, see `Picture::at`, but what two of them have in common is only calculated once.

use std::ops::Range;

use glam::{Vec2, Vec4, vec2};

use crate::color::Light;
use crate::shape::{Picture, multiplied};

/// A picture that isn't turned, in the size in which it is shown
pub(crate) struct Scaled<'a> {
    look: &'a Picture,
    at: Vec2,
    light: Light,
    /// Of which pixels each one is made, and how much there is of them
    columns: Parts,
    /// The first column
    first: i32,
    /// Rows of the picture that were already made larger or smaller, and which ones these are
    rows: Vec<(u32, Vec<Vec4>)>,
    result: Vec<Vec4>,
    /// Several pixels become one.
    is_mean: bool,
}

/// What each of a row of pixels is made of: as many parts for all of them
struct Parts {
    count: usize,
    all: Vec<(u32, f32)>,
}

/// More samples than these for one pixel are never taken, see `Picture::at`.
const MOST: f32 = 8.0;

/// The parts of some pixels in one direction. `place` is where the middle of the first one is in the picture.
fn parts(places: impl Iterator<Item = f32>, pace: f32, samples: u32, size: u32) -> Parts {
    let share = 1.0 / samples as f32;
    let last = size.saturating_sub(1);
    let mut all = Vec::new();
    for place in places {
        for i in 0..samples {
            let offset = (i as f32 + 0.5) * share - 0.5;
            let at = place + offset * pace - 0.5;
            let (floor, part) = (at.floor(), at - at.floor());
            let of = |x: f32| (x.max(0.0) as u32).min(last);
            all.push((of(floor), (1.0 - part) * share));
            all.push((of(floor + 1.0), part * share));
        }
    }
    Parts {
        count: samples as usize * 2,
        all,
    }
}

impl<'a> Scaled<'a> {
    /// `at` is where the picture is, and `columns` which ones are needed.
    pub fn new(look: &'a Picture, at: Vec2, columns: Range<i32>) -> Option<Self> {
        let pace = look.pace();
        if look.is_sharp || look.image.rect().is_empty() {
            return None;
        }
        let is_mean = pace.abs().max_element() > 1.5;
        let samples = Self::samples(pace.x, is_mean);
        let places = columns.clone();
        let places = places.map(|x| look.source(vec2(x as f32 + 0.5, 0.0) - at).x);
        Some(Self {
            look,
            at,
            light: Light::get(),
            columns: parts(places, pace.x.abs(), samples, look.image.size().x),
            first: columns.start,
            rows: Vec::new(),
            result: Vec::new(),
            is_mean,
        })
    }

    fn samples(pace: f32, is_mean: bool) -> u32 {
        match is_mean {
            true => pace.abs().ceil().clamp(1.0, MOST) as u32,
            false => 1,
        }
    }

    /// The colors from a place on in a row, multiplied with their alpha
    pub fn row(&mut self, y: i32, start: i32) -> impl Iterator<Item = Vec4> {
        let pace = self.look.pace().y;
        let place = self.look.source(vec2(0.0, y as f32 + 0.5) - self.at).y;
        let samples = Self::samples(pace, self.is_mean);
        let size = self.look.image.size().y;
        let mut needed = parts([place].into_iter(), pace.abs(), samples, size).all;
        needed.retain(|(_, share)| *share > 0.0);
        self.rows
            .retain(|(row, _)| needed.iter().any(|(needed, _)| needed == row));
        let count = self.columns.all.len() / self.columns.count;
        self.result.clear();
        self.result.resize(count, Vec4::ZERO);
        for (row, share) in needed {
            let known = self.rows.iter().position(|(known, _)| *known == row);
            let known = known.unwrap_or_else(|| {
                self.rows.push((row, self.along(row)));
                self.rows.len() - 1
            });
            let line = &self.rows[known].1;
            for (sum, color) in self.result.iter_mut().zip(line) {
                *sum += *color * share;
            }
        }
        let (tint, is_mean) = (self.look.tint, self.is_mean);
        let faint = tint.truncate().extend(1.0) * tint.w;
        let from = (start - self.first) as usize;
        let colors = self.result[from..].iter();
        colors.map(move |color| match is_mean {
            true => *color * faint,
            false => multiplied(*color * tint),
        })
    }

    /// A row of the picture with the right width
    fn along(&self, row: u32) -> Vec<Vec4> {
        let (light, is_mean) = (self.light, self.is_mean);
        let row = self.look.image.row(row);
        let color = |(x, share): &(u32, f32)| {
            let color = light.decode(row[*x as usize]);
            // Those that one doesn't see must not change the color of a mean.
            let color = if is_mean { multiplied(color) } else { color };
            color * *share
        };
        let pixels = self.columns.all.chunks_exact(self.columns.count);
        pixels.map(|parts| parts.iter().map(color).sum()).collect()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use glam::{Affine2, Mat2, UVec2};

    use super::*;
    use crate::*;

    fn image(size: UVec2, is_opaque: bool) -> Arc<Pixmap> {
        let pixels = (0..size.element_product()).map(|i| {
            let (x, y) = (i % size.x, i / size.x);
            let alpha = if is_opaque {
                255
            } else {
                (x * 9 + y * 5) & 0xff
            };
            alpha << 24 | (x * 7 & 0xff) << 16 | (y * 11 & 0xff) << 8 | ((x ^ y) * 5 & 0xff)
        });
        Arc::new(Pixmap::from_pixels(size, pixels.collect()))
    }

    /// What is faster has to look the same as asking for each pixel, which something does that is turned very slightly.
    #[test]
    fn pictures_are_the_same_as_pixel_by_pixel() {
        let draw = |look: &Look, place: Affine2, clip: &Clip| {
            let mut target = Pixmap::from_pixels(UVec2::new(90, 70), vec![0xff60_80a0; 6300]);
            let items = [Item::new((1, 0), place, clip.clone(), look.clone())];
            // In two parts, as anything can be new
            for part in [IRect::new(0, 0, 41, 70), IRect::new(41, 0, 90, 70)] {
                let (mut none, options) = (Surfaces::default(), Options::default());
                paint(
                    &items,
                    &Region::from(part),
                    &mut target,
                    &mut none,
                    &options,
                );
            }
            target
        };
        let round = ClipShape {
            shape: RoundBox::new(vec2(60.0, 50.0), Corners::all(12.0)),
            to_local: Affine2::from_translation(vec2(-20.0, -6.0)),
        };
        let clipped = Clip {
            shapes: vec![round],
            ..Clip::all()
        };
        let size = vec2(70.0, 50.0);
        for is_opaque in [true, false] {
            let image = image(UVec2::new(70, 50), is_opaque);
            for (i, scale) in [1.0, 0.4, 0.83, 1.3, 2.6, -1.0].into_iter().enumerate() {
                for (corner, alpha) in [(0.0, 1.0), (9.0, 1.0), (0.0, 0.4)] {
                    for clip in [&Clip::all(), &clipped] {
                        let part = size * f32::abs(scale).min(1.0);
                        let from = match scale > 0.0 {
                            true => (Vec2::ZERO, part),
                            false => (vec2(part.x, 0.0), vec2(0.0, part.y)),
                        };
                        let shown = part / f32::abs(scale);
                        let look = Look::Picture(Picture {
                            shape: RoundBox::new(shown, Corners::all(corner)),
                            image: image.clone(),
                            to: (Vec2::ZERO, shown),
                            from,
                            tint: Vec4::new(1.0, 0.9, 1.0, alpha),
                            is_sharp: false,
                            is_opaque: is_opaque && alpha == 1.0,
                        });
                        let at = vec2(5.0, 3.0) + 0.25 * f32::from(i % 2 == 1);
                        let whole = draw(&look, Affine2::from_translation(at), clip);
                        let turned = Mat2::from_angle(1.1e-5);
                        let slow = draw(&look, Affine2::from_mat2_translation(turned, at), clip);
                        // As light, as steps of dark colors are smaller than what is turned by that
                        // The mean of translucent ones is made in another order.
                        let most = if is_opaque { 0.01 } else { 0.03 };
                        let pairs = whole.pixels.iter().zip(&slow.pixels);
                        let wrong = pairs
                            .filter(|(a, b)| !decode(**a).abs_diff_eq(decode(**b), most))
                            .count();
                        // Those at an edge can be on its other side.
                        assert!(wrong <= 2, "{is_opaque} {scale} {corner} {alpha}: {wrong}");
                    }
                }
            }
        }
    }
}
