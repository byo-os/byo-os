//! Photos on screens with few colors.
//!
//! Each pixel gets the closest color, and what is wrong about it is spread to the pixels around it that come next. That shows
//! much more than a pattern, but a pixel depends on all before it. So a photo is done as a whole and by itself, and kept:
//! otherwise all below it would flicker whenever something in front of it moves.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

use glam::{Affine2, IVec2, UVec2, Vec2, Vec3};

use crate::color::encode;
use crate::item::{Clip, Item};
use crate::paint::{Options, Surfaces, paint};
use crate::paper::{Paper, Screen, gray};
use crate::pixmap::Pixmap;
use crate::region::{IRect, Region};

/// Smaller pictures, and those with fewer colors, aren't photos.
const LEAST_SIDE: u32 = 48;
const LEAST_COLORS: usize = 90;
/// How much light can be passed on. With less, pictures with few inks get another brightness. With no limit, colors that no mix
/// of the inks can reach would run into what is next to them.
const MOST_WRONG: f32 = 1.5;
/// Larger ones would need too much memory. They get noise.
const MOST: i64 = 1 << 23;

/// A photo at its place on a screen
#[derive(Debug)]
pub struct Photo {
    /// Where it is
    rect: IRect,
    /// Its pixels, as it was drawn
    own: Arc<Pixmap>,
    /// The same with the colors of the screen
    shown: Arc<Pixmap>,
}

/// Whether something has so many colors that it is a photo, and not an icon or a picture of a window
pub fn is_photo(picture: &Pixmap) -> bool {
    let size = picture.size();
    if size.min_element() < LEAST_SIDE {
        return false;
    }
    let pace = (size.max_element() / 64).max(1) as usize;
    let rows = (0..size.y).step_by(pace);
    let pixels = rows.flat_map(|y| picture.row(y).iter().step_by(pace));
    let colors: HashSet<u32> = pixels.map(|p| p & 0xf8_f8f8).collect();
    colors.len() >= LEAST_COLORS
}

impl Photo {
    /// `own` is what was drawn at `rect`, which has its size. Only what is opaque gets other colors.
    pub fn new(paper: &Paper, rect: IRect, own: Pixmap) -> Self {
        let shown = Arc::new(paper.spread(&own));
        let own = Arc::new(own);
        Self { rect, own, shown }
    }

    /// A picture that is `by` away from where its item says it is, as it would be without anything in front of it or around it
    pub fn of(paper: &Paper, item: &Item, by: IVec2) -> Option<Self> {
        let place = |by: Vec2| {
            let place = Affine2::from_translation(by) * item.place;
            Item::new(item.key, place, Clip::all(), item.look.clone())
        };
        let rect = place(by.as_vec2()).bounds();
        if rect.is_empty() || rect.area() > MOST {
            return None;
        }
        let corner = IVec2::new(rect.x0, rect.y0);
        let item = place((by - corner).as_vec2());
        let mut own = Pixmap::new(UVec2::new(rect.width() as u32, rect.height() as u32));
        let (all, options) = (Region::from(own.rect()), Options::default());
        paint(&[item], &all, &mut own, &mut Surfaces::default(), &options);
        Some(Self::new(paper, rect, own))
    }

    /// The same at another place
    pub fn shifted(&self, by: IVec2) -> Self {
        Self {
            rect: self.rect.shifted(by),
            own: self.own.clone(),
            shown: self.shown.clone(),
        }
    }

    /// It is the other one, `by` away from there.
    pub(crate) fn is_like(&self, old: &Self, by: IVec2) -> bool {
        Arc::ptr_eq(&self.shown, &old.shown) && self.rect == old.rect.shifted(by)
    }

    pub fn rect(&self) -> IRect {
        self.rect
    }

    /// How much memory it needs
    pub fn bytes(&self) -> usize {
        (self.own.pixels.len() + self.shown.pixels.len()) * 4
    }

    /// Its pixels in a row, if it has all of these: as they were drawn, and as they are shown
    pub(crate) fn row(&self, y: i32, x: Range<i32>) -> Option<(&[u32], &[u32])> {
        let rect = &self.rect;
        if y < rect.y0 || y >= rect.y1 || x.start < rect.x0 || x.end > rect.x1 {
            return None;
        }
        let columns = (x.start - rect.x0) as usize..(x.end - rect.x0) as usize;
        let y = (y - rect.y0) as u32;
        Some((
            &self.own.row(y)[columns.clone()],
            &self.shown.row(y)[columns],
        ))
    }
}

/// To which pixels what is wrong goes, in the direction of the row and down, and how much of it
type Kernel = &'static [(i32, usize, f32)];

/// Robert Floyd and Louis Steinberg
const ALL: Kernel = &[
    (1, 0, 7.0 / 16.0),
    (-1, 1, 3.0 / 16.0),
    (0, 1, 5.0 / 16.0),
    (1, 1, 1.0 / 16.0),
];
/// Bill Atkinson, for the first Macintosh. A quarter is lost, so what is dark or bright gets clear areas.
const SOME: Kernel = &[
    (1, 0, 1.0 / 8.0),
    (2, 0, 1.0 / 8.0),
    (-1, 1, 1.0 / 8.0),
    (0, 1, 1.0 / 8.0),
    (1, 1, 1.0 / 8.0),
    (0, 2, 1.0 / 8.0),
];

impl Paper {
    fn spread(&self, own: &Pixmap) -> Pixmap {
        let kernel = match self.screen {
            Screen::Mono => SOME,
            _ => ALL,
        };
        let is_gray = matches!(self.screen, Screen::Mono | Screen::Gray(_));
        let size = own.size();
        let width = size.x as usize;
        let mut shown = Pixmap::new(size);
        let mut known: HashMap<u32, (Vec3, bool)> = HashMap::new();
        // What is wrong in this row and the next two, with two more pixels at each side
        let mut rows = [0, 1, 2].map(|_| vec![Vec3::ZERO; width + 4]);
        for y in 0..size.y {
            let source = own.row(y);
            let to = shown.row_mut(y);
            // Every other row goes back, or there would be diagonal traces.
            let way = if y % 2 == 0 { 1 } else { -1 };
            for i in 0..width {
                let x = if way > 0 { i } else { width - 1 - i };
                let pixel = source[x];
                if pixel >> 24 != 0xff {
                    to[x] = pixel;
                    continue;
                }
                let pixel = match is_gray {
                    true => {
                        let [b, g, r, _] = pixel.to_le_bytes();
                        (u32::from(gray(r, g, b)) * 0x01_0101) | 0xff00_0000
                    }
                    false => pixel,
                };
                let (light, is_gray) = *known.entry(pixel).or_insert_with(|| self.reachable(pixel));
                let goal = light + rows[0][x + 2];
                let near = encode(goal.clamp(Vec3::ZERO, Vec3::ONE).extend(1.0));
                let (color, light) = match is_gray {
                    true => self.nearest_gray(near),
                    false => self.nearest(near),
                };
                to[x] = color;
                // Colors that no mix of the others can reach would make it more and more wrong.
                let error = (goal - light).clamp(Vec3::splat(-MOST_WRONG), Vec3::splat(MOST_WRONG));
                for (right, down, share) in kernel {
                    let at = x as i32 + 2 + right * way;
                    rows[*down][at as usize] += error * *share;
                }
            }
            rows.rotate_left(1);
            rows[2].fill(Vec3::ZERO);
        }
        shown
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Area, Dither, Ink, Inks};

    fn sky() -> Pixmap {
        let size = UVec2::new(96, 80);
        let pixels = (0..size.x * size.y).map(|i| {
            let (x, y) = (i % size.x, i / size.x);
            let wave = ((x as f32 / 9.0).sin() * (y as f32 / 7.0).cos() * 50.0) as i32;
            let v = |base: i32| (base + wave).clamp(0, 255) as u32;
            0xff00_0000 | v(60 + x as i32) << 16 | v(90 + y as i32) << 8 | v(200 - y as i32)
        });
        Pixmap::from_pixels(size, pixels.collect())
    }

    #[test]
    fn photos_are_as_bright_as_before() {
        assert!(is_photo(&sky()));
        assert!(!is_photo(&Pixmap::from_pixels(
            UVec2::splat(99),
            vec![0xff12_3456; 99 * 99]
        )));
        // All colors of the picture are between these, or no mix could be right.
        let inks = [
            0x00_0000, 0xff_ffff, 0xff_0000, 0x00_ff00, 0x00_00ff, 0xff_8000,
        ];
        let inks = inks.map(|color| Ink {
            color: color | 0xff00_0000,
            seen: color | 0xff00_0000,
        });
        let inks = Inks::new(&inks).unwrap();
        for screen in [
            Screen::Gray(4),
            Screen::Color(4),
            Screen::Bits(5, 6, 5),
            Screen::Bits(3, 3, 2),
            Screen::Inks(Inks::vga()),
            Screen::Inks(inks),
            Screen::Indexed,
        ] {
            let paper = Paper::new(screen);
            let shown = paper.spread(&sky());
            let mean = |p: &Pixmap| {
                let all = p
                    .pixels
                    .iter()
                    .map(|p| match matches!(screen, Screen::Gray(_)) {
                        true => {
                            let [b, g, r, _] = p.to_le_bytes();
                            crate::color::decode(u32::from(gray(r, g, b)) * 0x01_0101).truncate()
                        }
                        false => crate::color::decode(*p).truncate(),
                    });
                all.sum::<Vec3>() / p.pixels.len() as f32
            };
            let by = (mean(&shown) - mean(&sky())).abs().max_element();
            assert!(by < 0.01, "{by}: {screen:?}");
        }
    }

    #[test]
    fn blue_photos_arent_orange() {
        let orange = 0xffff_8000;
        let inks = [0xff00_0000, 0xffff_ffff, orange].map(|color| Ink { color, seen: color });
        let paper = Paper::new(Screen::Inks(Inks::new(&inks).unwrap()));
        let photo = |color: [u32; 3]| {
            let pixels = (0..64 * 64).map(|i| {
                let [r, g, b] = color.map(|v| v + i % 64 / 4);
                0xff00_0000 | r << 16 | g << 8 | b
            });
            let shown = paper.spread(&Pixmap::from_pixels(UVec2::splat(64), pixels.collect()));
            shown.pixels.iter().filter(|p| **p == orange).count()
        };
        assert_eq!(photo([40, 80, 180]), 0);
        assert_eq!(photo([80, 50, 130]), 0);
        assert!(photo([190, 110, 40]) > 500);
    }

    #[test]
    fn dark_and_smooth_pictures_are_photos() {
        let size = UVec2::new(640, 360);
        let pixels = (0..size.x * size.y).map(|i| {
            let (x, y) = (i % size.x, i / size.x);
            0xff00_0000 | (x / 8) << 16 | (y / 8) << 8 | (20 + (x + y) / 10)
        });
        assert!(is_photo(&Pixmap::from_pixels(size, pixels.collect())));
    }

    #[test]
    fn what_is_in_front_changes_nothing_else() {
        let paper = Paper::new(Screen::Mono);
        let whole = sky();
        let photo = Arc::new(Photo::new(&paper, whole.rect(), whole.clone()));
        let areas = [Area {
            rect: whole.rect(),
            dither: Dither::Noise,
            by: IVec2::ZERO,
            photo: Some(photo),
        }];
        let mut before = Pixmap::new(whole.size());
        paper.show(&whole, &mut before, whole.rect(), &areas);
        let box_ = IRect::new(10, 12, 40, 30);
        let mut picture = whole.clone();
        for y in box_.y0..box_.y1 {
            picture.row_mut(y as u32)[10..40].fill(0xffff_ffff);
        }
        let mut after = before.clone();
        let changed = paper.show(&picture, &mut after, whole.rect(), &areas);
        assert!(box_.contains(&changed));
        assert!((12..30).all(|y| after.row(y)[10..40].iter().all(|p| *p == 0xffff_ffff)));
        paper.show(&whole, &mut after, box_, &areas);
        assert!(after == before);
    }
}
