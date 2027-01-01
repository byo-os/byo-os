//! Solid colors on screens that have only a few.
//!
//! A color between two others becomes a pattern of dots, and only some of these are even. Nobody sees that in a picture or
//! a gradient, but in something that has only one color. So those get the closest color with an even pattern. Lines are too
//! thin for patterns: they get a color that there is, and only dots if they are hardly different from what is around them.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock};

use glam::{Vec3, Vec4};

use crate::color::{decode, encode, from_srgb, to_srgb};
use crate::item::{Item, Look};
use crate::paper::{INKS, Mixed, Paper, Screen, gray};
use crate::shape::{Glyph, Glyphs, Mask};

/// How much there can be of the brighter one of two colors, in 16 parts. With 3 or 5, for example, it isn't even.
const EVEN: [u8; 9] = [0, 1, 2, 4, 8, 12, 14, 15, 16];
/// The same for inks, where a few dots of another color look like dirt
const EVEN_INKS: [u8; 5] = [2, 4, 8, 12, 14];
/// Steps between many grays are so small that one doesn't need more.
const HALVES: [u8; 3] = [0, 8, 16];

/// What is at most this wide is a line.
const LINE: f32 = 2.5;
/// A line that is less different than that from what it is on is made of dots, as a number of sRGB.
const FAINT: f32 = 0.38;
/// One can't see a line that is less different than that.
const UNSEEN: f32 = 0.012;
/// Something that is at least that different from what it is on stays different from it.
const SEEN: f32 = 0.03;
/// A picture with less than that of itself becomes checks, as something that is disabled did on the first screens.
const PALE: f32 = 0.75;

/// Parts of two inks, by the color that they give
static MIXES: LazyLock<HashMap<u32, Mixed>> = LazyLock::new(|| {
    let mut all = HashMap::new();
    let color = |light: Vec3| encode(light.extend(1.0));
    for (i, (a, light)) in INKS.iter().enumerate() {
        for (b, other) in &INKS[i + 1..] {
            for part in EVEN_INKS {
                let share = f32::from(part) / 16.0;
                let mixed = Vec3::from(*light) * share + Vec3::from(*other) * (1.0 - share);
                all.insert(color(mixed), Mixed::of(*a, part * 16, *b));
            }
        }
    }
    for (ink, light) in INKS {
        all.insert(color(Vec3::from(light)), Mixed::of(ink, 255, ink));
    }
    all
});

/// What a color is exactly made of, if it is one of those
pub(crate) fn known(rgb: u32) -> Option<Mixed> {
    MIXES.get(&(rgb | 0xff00_0000)).copied()
}

/// How even the steps between `count` colors can be
pub(crate) fn even(count: usize) -> &'static [u8] {
    if count < 8 { &EVEN } else { &HALVES }
}

fn light(pixel: u32) -> Vec4 {
    decode(pixel | 0xff00_0000)
}

/// How bright something looks, from 0 to 1
fn brightness(color: Vec4) -> f32 {
    let c = color.truncate();
    to_srgb(c.dot(Vec3::new(0.2126, 0.7152, 0.0722)).clamp(0.0, 1.0))
}

fn is_gray(pixel: u32) -> bool {
    let [b, g, r, _] = pixel.to_le_bytes();
    r.max(g).max(b) - r.min(g).min(b) < crate::paper::LEAST_COLOR
}

fn closest<T: Copy>(all: impl Iterator<Item = (T, Vec3)>, to: Vec3) -> Option<T> {
    let seen = |c: Vec3| c.map(|v| v.max(0.0).sqrt());
    let away = |c: &(T, Vec3)| (seen(c.1) - seen(to)).length_squared();
    let best = all.min_by(|a, b| away(a).total_cmp(&away(b)));
    best.map(|(one, _)| one)
}

impl Paper {
    /// The closest gray number of sRGB that is an even pattern, or with `is_pure`, one without any
    fn even_step(&self, value: u8, is_pure: bool) -> u8 {
        let parts = if is_pure {
            &[0, 16][..]
        } else {
            even(self.values.len())
        };
        let light = |v: u8| from_srgb(f32::from(v) / 255.0);
        let all = self.values.windows(2).flat_map(|pair| {
            let (low, high) = (light(pair[0]), light(pair[1]));
            let mixed = move |part: &u8| low + (high - low) * f32::from(*part) / 16.0;
            parts
                .iter()
                .map(move |p| (to_srgb(mixed(p)) * 255.0).round() as u8)
        });
        all.min_by_key(|v| v.abs_diff(value)).unwrap_or(value)
    }

    /// The closest color to an opaque one that is an even pattern
    pub fn solid(&self, color: Vec4) -> Vec4 {
        self.closest(color, false)
    }

    fn closest(&self, color: Vec4, is_pure: bool) -> Vec4 {
        let pixel = encode(color.truncate().extend(1.0));
        let [b, g, r, _] = pixel.to_le_bytes();
        match self.screen {
            Screen::Mono | Screen::Gray(_) => {
                let v = u32::from(self.even_step(gray(r, g, b), is_pure));
                light(v << 16 | v << 8 | v)
            }
            Screen::Color(_) => {
                let all = [b, g, r, 0xff].map(|v| self.even_step(v, is_pure));
                light(u32::from_le_bytes(all))
            }
            Screen::Inks => {
                let can = |mixed: &Mixed| {
                    let is_pure = !is_pure || mixed.inks[0] == mixed.inks[2];
                    is_pure && (!is_gray(pixel) || mixed.inks.iter().all(|ink| is_gray(*ink)))
                };
                // One that is so pale that it would be taken for a gray is none of either.
                let is_sure = |rgb: u32, mixed: &Mixed| {
                    is_gray(rgb) == mixed.inks.iter().all(|i| is_gray(*i))
                };
                let all = MIXES
                    .iter()
                    .filter(|(rgb, mixed)| can(mixed) && is_sure(**rgb, mixed));
                let all = all.map(|(rgb, _)| (*rgb, light(*rgb).truncate()));
                closest(all, color.truncate()).map_or(color, light)
            }
        }
    }

    /// The color of a line, and whether it is only dots. `below` is what it is on, if that is known.
    fn line(&self, color: Vec4, below: Option<Vec4>) -> (Vec4, bool) {
        let pure = self.closest(color, true);
        let Some(below) = below else {
            return (pure, false);
        };
        let by = brightness(color) - brightness(below);
        if by.abs() < UNSEEN {
            return (pure, pure != self.closest(below, true));
        }
        let around = self.solid(below);
        let has_few = self.values.len() < 8;
        // What is around it may have dots of its own. It has to be another color than all of them then.
        let is_even = around == self.closest(below, true);
        if has_few && !is_even && is_gray(encode(pure)) {
            let end = if by < 0.0 { 0.0 } else { 1.0 };
            return (Vec3::splat(end).extend(1.0), false);
        }
        if (pure - around).abs().max_element() > 1e-3 {
            return (pure, false);
        }
        match self.next(around, by, true) {
            Some(next) => (next, has_few && by.abs() < FAINT),
            None => (pure, false),
        }
    }

    /// The same for a translucent line on something that has more than one color
    fn line_on_all(&self, color: Vec4, is_dotted: bool) -> (Vec4, bool) {
        let pure = self.closest(color.truncate().extend(1.0), true);
        (pure, is_dotted && color.w < 0.5)
    }

    /// The next darker color, or brighter one if `by` is more than 0
    fn next(&self, from: Vec4, by: f32, is_pure: bool) -> Option<Vec4> {
        let towards = if by < 0.0 { Vec3::ZERO } else { Vec3::ONE };
        // In steps that look the same
        let start = from.truncate().max(Vec3::ZERO).powf(0.5);
        let mut next = (1..=64).map(|i| {
            let seen = start.lerp(towards, i as f32 / 64.0);
            self.closest((seen * seen).extend(1.0), is_pure)
        });
        next.find(|c| (*c - from).abs().max_element() > 1e-3)
    }

    /// The color of something on top of another one, which stays different from that if it was
    fn on(&self, color: Vec4, below: Option<Vec4>) -> Vec4 {
        let new = self.solid(color);
        let Some(below) = below else {
            return new;
        };
        let around = self.solid(below);
        let by = brightness(color) - brightness(below);
        if by.abs() < SEEN || (new - around).abs().max_element() > 1e-3 {
            return new;
        }
        self.next(around, by, false).unwrap_or(new)
    }

    /// Give everything in `items` that has only one color one that looks good on this screen. `clear` is what is behind all
    /// of them. What is translucent on top of only one color becomes opaque.
    pub fn tidy(&self, items: &mut [Item], clear: Vec4) {
        // What they were before
        let mut solids: Vec<Option<Vec4>> = Vec::with_capacity(items.len());
        for i in 0..items.len() {
            let (before, rest) = items.split_at_mut(i);
            let item = &mut rest[0];
            let bounds = item.bounds();
            let below = || {
                let first = before.iter().zip(&solids).rev().find(|(other, _)| {
                    let can = !matches!(other.look, Look::Capture(_));
                    can && other.bounds().touches(&bounds) && !other.hollow().contains(&bounds)
                });
                match first {
                    Some((other, color)) => color.filter(|_| other.bounds().contains(&bounds)),
                    None => (clear.w >= 1.0).then_some(clear),
                }
            };
            // Something translucent, on top of that
            let on = |color: Vec4, below: Option<Vec4>| {
                let opaque = (color.w >= 1.0).then_some(color);
                opaque.or_else(|| Some(below?.lerp(color, color.w).truncate().extend(1.0)))
            };
            let mut solid = None;
            match &mut item.look {
                Look::Fill(l) if !l.is_inverted && l.color.w > 0.0 => {
                    let size = l.shape.size();
                    if size.min_element() < LINE && size.max_element() > 2.0 * LINE {
                        let below = below();
                        if let Some(color) = on(l.color, below) {
                            let (color, is_dotted) = self.line(color, below);
                            l.color = color;
                            item.dots = is_dotted.then(|| size.min_element().round().max(1.0));
                        }
                    } else {
                        let below = below();
                        if let Some(color) = on(l.color, below) {
                            solid = Some(color);
                            l.color = self.on(color, below);
                        }
                    }
                }
                Look::Border(l) if l.colors.iter().any(|c| c.w > 0.0) => {
                    let below = below();
                    let width = l.widths.max_element();
                    let mut is_dotted = true;
                    for color in l.colors.iter_mut().filter(|c| c.w > 0.0) {
                        let Some(seen) = on(*color, below) else {
                            // It is on several colors, each of which would make another pattern of it.
                            match width < LINE && !self.is_smooth() {
                                true => (*color, is_dotted) = self.line_on_all(*color, is_dotted),
                                false => is_dotted = false,
                            }
                            continue;
                        };
                        *color = match width < LINE {
                            true => {
                                let (color, has_dots) = self.line(seen, below);
                                is_dotted &= has_dots;
                                color
                            }
                            false => {
                                is_dotted = false;
                                self.on(seen, below)
                            }
                        };
                    }
                    item.dots = is_dotted.then(|| width.round().max(1.0));
                }
                // Letters are only lines, which have to be easy to read.
                Look::Glyphs(l) if !self.is_smooth() => {
                    let below = below();
                    let tidied = |glyph: &Glyph| {
                        let can = matches!(*glyph.mask, Mask::Alpha { .. }) && glyph.color.w > 0.0;
                        let color = on(glyph.color, below).filter(|_| can)?;
                        Some(self.line(color, below).0)
                    };
                    let colors: Vec<_> = l.0.iter().map(tidied).collect();
                    let is_new = l.0.iter().zip(&colors);
                    if is_new
                        .into_iter()
                        .any(|(g, c)| c.is_some_and(|c| c != g.color))
                    {
                        let mut all = Glyphs::clone(l);
                        for (glyph, color) in all.0.iter_mut().zip(colors) {
                            glyph.color = color.unwrap_or(glyph.color);
                        }
                        *l = Arc::new(all);
                    }
                }
                Look::Picture(l) if self.values.len() == 2 && l.tint.w > 0.0 && l.tint.w < PALE => {
                    l.tint.w = 1.0;
                    item.dots = Some(1.0);
                }
                _ => {}
            }
            solids.push(solid);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::item::Clip;
    use crate::paint::{Options, Surfaces, paint};
    use crate::pixmap::Pixmap;
    use crate::region::Region;
    use crate::shape::{Border, Corners, Fill, RoundBox};
    use glam::{Affine2, UVec2, Vec2, vec2};

    const SIZE: UVec2 = UVec2::splat(32);

    fn fill(key: u64, at: Vec2, size: Vec2, color: u32, alpha: f32) -> Item {
        let look = Look::Fill(Fill {
            shape: RoundBox::new(size, Corners::default()),
            color: light(color).truncate().extend(alpha),
            is_inverted: false,
        });
        Item::new((key, 0), Affine2::from_translation(at), Clip::all(), look)
    }

    fn shown(screen: Screen, mut items: Vec<Item>) -> Pixmap {
        let paper = Paper::new(screen);
        paper.tidy(&mut items, Vec4::ONE);
        let mut drawn = Pixmap::new(SIZE);
        let options = Options {
            clear: u32::MAX,
            is_smooth: paper.is_smooth(),
            ..Options::default()
        };
        let all = Region::from(drawn.rect());
        paint(&items, &all, &mut drawn, &mut Surfaces::new(), &options);
        let mut to = Pixmap::new(SIZE);
        paper.show(&drawn, &mut to, drawn.rect());
        to
    }

    /// Each 8 × 8 pixels look the same.
    fn is_even(image: &Pixmap) -> bool {
        let at = |x: u32, y: u32| image.row(y)[x as usize];
        let all = (0..32).flat_map(|y| (0..32).map(move |x| (x, y)));
        all.into_iter().all(|(x, y)| at(x, y) == at(x % 4, y % 4))
    }

    #[test]
    fn solid_colors_are_even() {
        let screens = [
            Screen::Mono,
            Screen::Gray(4),
            Screen::Gray(16),
            Screen::Color(16),
            Screen::Inks,
        ];
        for screen in screens {
            for v in (0..=255_u32).step_by(3) {
                for color in [v << 16 | v << 8 | v, v << 16 | 0x40c0, 0xc0_0000 | v << 8] {
                    let all = vec![fill(1, Vec2::ZERO, SIZE.as_vec2(), color, 1.0)];
                    let image = shown(screen, all);
                    assert!(
                        is_even(&image),
                        "{screen:?} {color:x} {:x?}",
                        &image.pixels[..8]
                    );
                }
            }
        }
    }

    #[test]
    fn they_stay_as_they_are() {
        for screen in [
            Screen::Mono,
            Screen::Gray(4),
            Screen::Gray(16),
            Screen::Color(4),
            Screen::Inks,
        ] {
            let paper = Paper::new(screen);
            for v in (0..=0xff_ffff_u32).step_by(0x3713) {
                let once = encode(paper.solid(light(v)));
                assert_eq!(encode(paper.solid(light(once))), once, "{screen:?} {v:x}");
            }
        }
    }

    #[test]
    fn what_is_translucent_is_even_too() {
        let all = vec![
            fill(1, Vec2::ZERO, SIZE.as_vec2(), 0xff_ffff, 1.0),
            fill(2, Vec2::ZERO, SIZE.as_vec2(), 0, 0.17),
        ];
        let image = shown(Screen::Mono, all);
        assert!(is_even(&image) && image.pixels.contains(&0xff00_0000));
    }

    #[test]
    fn round_lines_have_no_double_pixels() {
        for size in 9..30_u32 {
            let shape = RoundBox::new(Vec2::splat(size as f32), Corners::all(size as f32 / 2.0));
            let look = Look::Border(Border {
                shape,
                widths: Vec4::ONE,
                colors: [Vec4::new(0.0, 0.0, 0.0, 1.0); 4],
            });
            let place = Affine2::from_translation(Vec2::ONE);
            let image = shown(
                Screen::Mono,
                vec![Item::new((1, 0), place, Clip::all(), look)],
            );
            let is_line = |x: u32, y: u32| image.pixels[(y * SIZE.x + x) as usize] == 0xff00_0000;
            let mut count = 0;
            for (x, y) in (1..=size).flat_map(|x| (1..=size).map(move |y| (x, y))) {
                if !is_line(x, y) {
                    continue;
                }
                count += 1;
                // With one to the left or right and one above or below, one could be left out.
                let has = [
                    is_line(x - 1, y) || is_line(x + 1, y),
                    is_line(x, y - 1) || is_line(x, y + 1),
                ];
                assert!(has != [true, true], "{size}: {x}, {y}");
                let around = (x - 1..=x + 1).flat_map(|a| (y - 1..=y + 1).map(move |b| (a, b)));
                let next = around.filter(|(a, b)| is_line(*a, *b)).count() - 1;
                assert_eq!(next, 2, "{size}: {x}, {y}");
            }
            assert!(count > 2 * size, "{size}: {count}");
        }
    }

    #[test]
    fn dots_are_even_all_around() {
        let mut shapes = Vec::new();
        for (w, h) in (9..30).flat_map(|w| (9..30).map(move |h| (w, h))) {
            let most = w.min(h) as f32 / 2.0;
            shapes.extend([4.0, 5.5, 7.0, 8.0, most].map(|r| (w, h, r.min(most))));
        }
        for (w, h, radius) in shapes {
            let drawn = |dots: Option<f32>| {
                let look = Look::Border(Border {
                    shape: RoundBox::new(vec2(w as f32, h as f32), Corners::all(radius)),
                    widths: Vec4::ONE,
                    colors: [Vec4::new(0.0, 0.0, 0.0, 1.0); 4],
                });
                let place = Affine2::from_translation(Vec2::ONE);
                let mut item = Item::new((1, 0), place, Clip::all(), look);
                item.dots = dots;
                let mut drawn = Pixmap::new(SIZE);
                let options = Options {
                    clear: u32::MAX,
                    is_smooth: false,
                    ..Options::default()
                };
                let all = Region::from(drawn.rect());
                paint(&[item], &all, &mut drawn, &mut Surfaces::new(), &options);
                drawn
            };
            let (line, dots) = (drawn(None), drawn(Some(1.0)));
            let has =
                |of: &Pixmap, x: u32, y: u32| of.pixels[(y * SIZE.x + x) as usize] != u32::MAX;
            for (x, y) in (1..=w).flat_map(|x| (1..=h).map(move |y| (x, y))) {
                let own = has(&dots, x, y);
                assert!(has(&line, x, y) || !own);
                if !has(&line, x, y) {
                    continue;
                }
                let around = (x - 1..=x + 1).flat_map(|a| (y - 1..=y + 1).map(move |b| (a, b)));
                let next = around.filter(|at| *at != (x, y) && has(&line, at.0, at.1));
                let next: Vec<bool> = next.map(|(a, b)| has(&dots, a, b)).collect();
                // Each dot is between two gaps, and each gap between two dots.
                assert_eq!(next, [!own; 2], "{w} x {h}, {radius}: {x}, {y}");
            }
        }
    }

    #[test]
    fn a_line_on_several_colors_is_as_even() {
        let line = |alpha: f32| {
            let look = Look::Border(Border {
                shape: RoundBox::new(Vec2::splat(20.0), Corners::all(6.0)),
                widths: Vec4::ONE,
                colors: [Vec4::new(0.0, 0.0, 0.0, alpha); 4],
            });
            let place = Affine2::from_translation(Vec2::splat(4.0));
            let all = vec![
                fill(1, Vec2::ZERO, vec2(32.0, 15.0), 0xff_ffff, 1.0),
                Item::new((2, 0), place, Clip::all(), look),
            ];
            let image = shown(Screen::Mono, all);
            image.pixels.iter().filter(|p| **p == 0xff00_0000).count()
        };
        assert_eq!(line(0.2) * 2, line(0.8));
    }

    #[test]
    fn what_is_pale_is_still_there() {
        for (color, is_there) in [(0xf0_f0f0, true), (0xfd_fdfd, false)] {
            let all = vec![
                fill(1, Vec2::ZERO, SIZE.as_vec2(), 0xff_ffff, 1.0),
                fill(2, Vec2::splat(8.0), Vec2::splat(16.0), color, 1.0),
            ];
            let image = shown(Screen::Mono, all);
            assert_eq!(image.pixels.contains(&0xff00_0000), is_there, "{color:x}");
        }
    }

    #[test]
    fn lines() {
        let row = |color: u32, behind: u32| {
            let all = vec![
                fill(1, Vec2::ZERO, SIZE.as_vec2(), behind, 1.0),
                fill(2, vec2(1.0, 5.0), vec2(30.0, 1.0), color, 1.0),
            ];
            let image = shown(Screen::Mono, all);
            let row = image.row(5)[1..31].iter();
            row.map(|p| if p & 1 == 1 { '#' } else { '.' })
                .collect::<String>()
        };
        assert_eq!(row(0x60_6060, 0xff_ffff), ".".repeat(30));
        assert_eq!(row(0xe0_e0e0, 0xff_ffff), ".#".repeat(15));
        assert_eq!(row(0x30_3030, 0), "#.".repeat(15));
        assert_eq!(row(0xff_ffff, 0xff_ffff), "#".repeat(30));
        // On top of a pattern
        assert_eq!(row(0x80_8080, 0xc0_c0c0), ".".repeat(30));
        assert_eq!(row(0xff_ffff, 0xc0_c0c0), "#".repeat(30));
    }

    #[test]
    fn outlines_have_no_gaps() {
        let size = vec2(31.0, 31.0);
        let border = Look::Border(Border {
            shape: RoundBox::new(size, Corners::all(12.0)),
            widths: Vec4::ONE,
            colors: [light(0x50_5050); 4],
        });
        let item = Item::new((1, 0), Affine2::IDENTITY, Clip::all(), border);
        let image = shown(Screen::Mono, vec![item]);
        // Nobody gets from the middle to the outside.
        let mut seen = vec![false; 32 * 32];
        let mut next = vec![(16_usize, 16_usize)];
        while let Some((x, y)) = next.pop() {
            if image.row(y as u32)[x] & 1 == 0 || std::mem::replace(&mut seen[y * 32 + x], true) {
                continue;
            }
            assert!(x > 0 && y > 0 && x < 31 && y < 31, "{x} {y}");
            next.extend([(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)]);
        }
    }
}
