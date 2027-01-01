//! BYO/OS: letters for screens that only have a few colors, such as e-ink in black and white. Each pixel is part of a letter
//! or not, so strokes have to be right at pixels, and can't be lost or twice as wide because of where they happen to be.

use std::sync::Arc;

use skrifa::instance::{LocationRef, NormalizedCoord, Size};
use skrifa::outline::{
    DrawSettings, Engine, GlyphStyles, HintingInstance, HintingOptions, OutlinePen, Target,
};
use skrifa::raw::TableProvider;
use skrifa::{FontRef, GlyphId, MetadataProvider, Tag};
use swash::zeno::{Command, Mask, PathBuilder, Vector};

use crate::tuned::{Letters, Tuned};

/// How many sizes of fonts are kept
const KEPT: usize = 16;

/// From this size on, letters with strokes of two pixels or more have room for their real shape, see [`Fine::with_strokes`].
const LARGE: f32 = 17.5;

/// What was found out about fonts
#[derive(Default)]
pub struct HardCx {
    /// What was drawn by hand
    pub tuned: Arc<Tuned>,
    hinters: Hinters,
}

/// The hints for fonts in some sizes
#[derive(Default)]
pub(crate) struct Hinters {
    styles: Vec<((u64, u32), GlyphStyles)>,
    sizes: Vec<(Key, Hinter)>,
}

impl std::fmt::Debug for Hinters {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "Hinters({})", self.sizes.len())
    }
}

#[derive(PartialEq)]
struct Key {
    font: (u64, u32),
    size: u32,
    coords: Vec<i16>,
}

struct Hinter {
    instance: Option<HintingInstance>,
    /// How wide an upright stroke usually is, in pixels
    stem: f32,
    /// How wide upright and flat ones should be
    stems: (f32, f32),
    letters: Arc<Letters>,
}

/// A letter whose pixels are all or nothing
#[derive(Clone, Debug, PartialEq)]
pub struct HardGlyph {
    /// From where the letter begins
    pub left: i32,
    /// From the baseline, where less is higher
    pub top: i32,
    /// In pixels
    pub width: u32,
    /// In pixels
    pub height: u32,
    /// Row by row
    pub pixels: Vec<bool>,
}

impl HardGlyph {
    /// How many pixels are free between this letter and another one that begins `advance` pixels later, where they are closest. 0 is if
    /// they touch, also at corners. There is none if they are at different heights.
    pub(crate) fn space_to(&self, other: &HardGlyph, advance: i32) -> Option<i32> {
        let row = |letter: &HardGlyph, y: i32| {
            let row = usize::try_from(y - letter.top).ok()?;
            let on = letter.pixels.chunks_exact(letter.width.max(1) as usize).nth(row)?;
            let first = on.iter().position(|is_on| *is_on)? as i32;
            let last = on.iter().rposition(|is_on| *is_on)? as i32;
            Some((letter.left + first, letter.left + last))
        };
        let rows = self.top..self.top + self.height as i32;
        let spaces = rows.filter_map(|y| {
            let (_, last) = row(self, y)?;
            let first = (y - 1..=y + 1).filter_map(|y| Some(row(other, y)?.0)).min()?;
            Some(advance + first - last - 1)
        });
        spaces.min()
    }

    /// This letter, which is `base` with something above, below or to the right, if that is `tuned` instead, and has `mark` above it
    fn with_base(
        &self,
        base: &HardGlyph,
        tuned: &HardGlyph,
        mark: Option<&HardGlyph>,
    ) -> Option<HardGlyph> {
        let pixels = |letter: &HardGlyph| -> Vec<(i32, i32)> {
            let width = letter.width.max(1) as usize;
            let on = letter.pixels.iter().enumerate().filter(|(_, is_on)| **is_on);
            let at = |i: usize| (letter.left + (i % width) as i32, letter.top + (i / width) as i32);
            on.map(|(i, _)| at(i)).collect()
        };
        let (base, tuned) = (pixels(base), pixels(tuned));
        let rows = |all: &[(i32, i32)]| {
            let rows = all.iter().map(|at| at.1);
            Some((rows.clone().min()?, rows.max()?))
        };
        let ((top, bottom), (new_top, new_bottom)) = (rows(&base)?, rows(&tuned)?);
        // Twice where the middle is
        let middle = |all: &[(i32, i32)]| {
            let columns = all.iter().map(|at| at.0);
            Some(columns.clone().min()? + columns.max()?)
        };
        let by = (middle(&tuned)? - middle(&base)?).div_euclid(2);
        let own = pixels(self);
        let above: Vec<_> = own.iter().copied().filter(|at| at.1 < top).collect();
        let marks = mark.filter(|_| !above.is_empty()).map(|mark| {
            // It is in the middle of the letter, except for slanted ones and so on.
            let (own, of_letter) = (middle(&above)? + 2 * by, middle(&tuned)?);
            let middle = if (own - of_letter).abs() <= 3 { of_letter } else { own };
            let left = (middle + 1 - mark.width as i32).div_euclid(2);
            let all = pixels(mark).into_iter();
            Some(all.map(move |(x, y)| (x - mark.left + left, y + new_top)).collect::<Vec<_>>())
        });
        let marks = marks.flatten();
        let has_mark = marks.is_some();
        // That of ď and ľ is next to the letter, and that of Ľ above its foot. If there is something above or below, others are only what
        // is different in the letter itself.
        let has_more = |y: &i32| *y < top || *y > bottom;
        let can_be_beside = !own.iter().any(|(_, y)| has_more(y));
        let is_beside = |x: i32, y: i32| can_be_beside && base.iter().filter(|at| at.1 == y).all(|at| at.0 < x);
        // What is nearly in the middle of a letter should be, also if the letter is drawn a bit wider.
        let aside = match (middle(&above), middle(&tuned)) {
            (Some(own), Some(of_letter)) if (own + 2 * by - of_letter).abs() <= 3 => {
                by - (own + 2 * by - of_letter).div_euclid(2)
            }
            _ => by,
        };
        let right = |all: &[(i32, i32)]| all.iter().map(|at| at.0).max();
        let (right, new_right) = (right(&base)?, right(&tuned)?);
        let others = own.into_iter().filter_map(|(x, y)| match y {
            y if y < top && has_mark => None,
            y if y < top => Some((x + aside, y + new_top - top)),
            y if y > bottom => Some((x + by, y + new_bottom - bottom)),
            _ if is_beside(x, y) => Some((x + new_right - right, y + new_top - top)),
            _ => None,
        });
        let all: Vec<_> = others.chain(marks.into_iter().flatten()).chain(tuned.iter().copied()).collect();
        let (left, right) = (all.iter().map(|at| at.0).min()?, all.iter().map(|at| at.0).max()?);
        let (top, bottom) = rows(&all)?;
        let (width, height) = (right - left + 1, bottom - top + 1);
        let mut pixels = vec![false; (width * height) as usize];
        for (x, y) in all {
            pixels[((y - top) * width + x - left) as usize] = true;
        }
        Some(HardGlyph {
            left,
            top,
            width: width as u32,
            height: height as u32,
            pixels,
        })
    }

    /// How many parts of it, or of what is around and in it, don't touch each other. Parts of it also touch at corners.
    pub fn parts(&self, is_ink: bool) -> usize {
        self.areas(is_ink).len()
    }

    /// How many pixels each of these has
    pub fn areas(&self, is_ink: bool) -> Vec<usize> {
        // With a line around it
        let (width, height) = (self.width as usize + 2, self.height as usize + 2);
        let mut left = vec![!is_ink; width * height];
        for (i, is_on) in self.pixels.iter().enumerate() {
            let at = (i / (width - 2) + 1) * width + i % (width - 2) + 1;
            left[at] = *is_on == is_ink;
        }
        let mut areas = Vec::new();
        while let Some(first) = left.iter().position(|is_left| *is_left) {
            let mut count = 0;
            left[first] = false;
            let mut next = vec![first];
            while let Some(at) = next.pop() {
                count += 1;
                let (x, y) = (at % width, at / width);
                for y_by in y.saturating_sub(1)..(y + 2).min(height) {
                    for x_by in x.saturating_sub(1)..(x + 2).min(width) {
                        let is_next = is_ink || x_by == x || y_by == y;
                        if is_next && std::mem::take(&mut left[y_by * width + x_by]) {
                            next.push(y_by * width + x_by);
                        }
                    }
                }
            }
            areas.push(count);
        }
        areas
    }
}

struct Path(Vec<Command>);

impl OutlinePen for Path {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to(Vector::new(x, -y));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to(Vector::new(x, -y));
    }
    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        self.0.quad_to(Vector::new(cx, -cy), Vector::new(x, -y));
    }
    fn curve_to(&mut self, ax: f32, ay: f32, bx: f32, by: f32, x: f32, y: f32) {
        let (a, b) = (Vector::new(ax, -ay), Vector::new(bx, -by));
        self.0.curve_to(a, b, Vector::new(x, -y));
    }
    fn close(&mut self) {
        self.0.close();
    }
}

impl HardCx {
    /// `id` stands for the font, and has to be another one for each.
    pub fn glyph(
        &mut self,
        font: (&[u8], u64, u32),
        size: f32,
        coords: &[i16],
        glyph: u16,
    ) -> Option<HardGlyph> {
        self.hinters.glyph(&self.tuned, font, size, coords, glyph)
    }
}

impl Hinters {
    pub(crate) fn glyph(
        &mut self,
        tuned: &Tuned,
        (data, id, index): (&[u8], u64, u32),
        size: f32,
        coords: &[i16],
        glyph: u16,
    ) -> Option<HardGlyph> {
        let font = FontRef::from_index(data, index).ok()?;
        let location: Vec<_> = coords.iter().map(|c| NormalizedCoord::from_bits(*c)).collect();
        let key = Key {
            font: (id, index),
            size: size.to_bits(),
            coords: coords.to_vec(),
        };
        let at = match self.sizes.iter().position(|(k, _)| *k == key) {
            Some(at) => at,
            None => {
                if self.sizes.len() >= KEPT {
                    self.sizes.remove(0);
                }
                let hinter = self.hinter(tuned, &font, &key, size, &location);
                self.sizes.push((key, hinter));
                self.sizes.len() - 1
            }
        };
        let hinter = &self.sizes[at].1;
        if let Some(letter) = hinter.letters.glyphs.get(&glyph) {
            return Some(letter.clone());
        }
        if let Some(found) = &hinter.letters.stand_in {
            let metrics = font.glyph_metrics(Size::new(size), LocationRef::new(&location));
            let usual = metrics.advance_width(glyph.into()).unwrap_or(0.0).round();
            if let Some(other) = found.glyph(glyph, usual) {
                return Some(other);
            }
        }
        let drawn = hinter.draw(&font, size, &location, glyph)?;
        let base = hinter.letters.base(glyph);
        let with_base = base.and_then(|(base, tuned, mark)| {
            let base = hinter.draw(&font, size, &location, base)?;
            drawn.with_base(&base, tuned.unwrap_or(&base), mark)
        });
        Some(with_base.unwrap_or(drawn))
    }

    fn hinter(
        &mut self,
        tuned: &Tuned,
        font: &FontRef,
        key: &Key,
        size: f32,
        location: &[NormalizedCoord],
    ) -> Hinter {
        let outlines = font.outline_glyphs();
        // Many fonts only have a few bytes there that turn hinting off, which isn't the same as having hints.
        let has_hints = font.data_for_tag(Tag::new(b"fpgm")).is_some();
        let has_others = font.data_for_tag(Tag::new(b"glyf")).is_none();
        let engine = if has_hints || has_others {
            Engine::AutoFallback
        } else {
            let known = self.styles.iter().find(|(k, _)| *k == key.font);
            let styles = match known {
                Some((_, styles)) => styles.clone(),
                None => {
                    if self.styles.len() >= KEPT {
                        self.styles.remove(0);
                    }
                    let new = GlyphStyles::new(&outlines);
                    self.styles.push((key.font, new.clone()));
                    new
                }
            };
            Engine::Auto(Some(styles))
        };
        let target = Target::Mono;
        let options = HintingOptions { engine, target };
        let at = LocationRef::new(location);
        let instance = HintingInstance::new(&outlines, Size::new(size), at, options).ok();
        let stem = |hinting| stem(font, size, location, hinting);
        let plain = stem(None).unwrap_or(size / 14.0);
        let letters = tuned.letters(font, key.font, size, &key.coords);
        let stems = letters.stems(plain);
        // Hinting has made them wider or thinner already.
        let hinted = instance.as_ref().filter(|_| stems != (plain, plain));
        let stem = hinted.and_then(|i| stem(Some(i))).unwrap_or(plain);
        Hinter {
            instance,
            stem,
            stems,
            letters,
        }
    }
}

/// How wide an upright stroke of this font is
pub(crate) fn stem(
    font: &FontRef,
    size: f32,
    location: &[NormalizedCoord],
    hinting: Option<&HintingInstance>,
) -> Option<f32> {
    ['l', 'I', 'H'].into_iter().find_map(|c| {
        let glyph = font.charmap().map(c)?;
        let path = outline(font, size, location, hinting, glyph)?;
        let fine = Fine::new(&path, 16);
        let middle = fine.top + fine.height / 2;
        let mut all = 0..fine.width;
        let (start, end) = all.find_map(|x| fine.run(fine.left + x, middle, false))?;
        Some((end - start) as f32 / 16.0)
    })
}

impl Hinter {
    /// As it is by itself
    fn draw(
        &self,
        font: &FontRef,
        size: f32,
        location: &[NormalizedCoord],
        glyph: u16,
    ) -> Option<HardGlyph> {
        let plain = outline(font, size, location, None, glyph.into())?;
        // Fonts that are made of pixels are right already.
        let instance = self.instance.as_ref().filter(|_| !is_of_pixels(&plain));
        let hinted = instance.and_then(|i| outline(font, size, location, Some(i), glyph.into()));
        let is_mirrored = Fine::new(&plain, 16).is_mirrored();
        let glyph = draw(
            &hinted.unwrap_or(plain),
            size,
            self.stem,
            self.stems,
        );
        Some(if is_mirrored { mirror(glyph) } else { glyph })
    }
}

pub(crate) fn outline(
    font: &FontRef,
    size: f32,
    location: &[NormalizedCoord],
    hinting: Option<&HintingInstance>,
    glyph: GlyphId,
) -> Option<Vec<Command>> {
    let glyph = font.outline_glyphs().get(glyph)?;
    let mut path = Path(Vec::new());
    let settings = match hinting {
        Some(instance) => DrawSettings::hinted(instance, false),
        None => DrawSettings::unhinted(Size::new(size), LocationRef::new(location)),
    };
    glyph.draw(settings, &mut path).ok()?;
    Some(path.0)
}

pub(crate) fn is_of_pixels(path: &[Command]) -> bool {
    let is_whole = |v: &Vector| (v.x - v.x.round()).abs() < 0.02 && (v.y - v.y.round()).abs() < 0.02;
    path.iter().all(|c| match c {
        Command::MoveTo(p) | Command::LineTo(p) => is_whole(p),
        Command::Close => true,
        _ => false,
    })
}

/// A letter in pixels that are much smaller, `scale` of them for each
pub(crate) struct Fine {
    mask: Vec<u8>,
    left: i32,
    top: i32,
    width: i32,
    height: i32,
}

impl Fine {
    /// Halfway between its top and bottom
    pub(crate) fn middle(&self) -> f32 {
        self.top as f32 + self.height as f32 / 2.0
    }

    /// As it is, if the pixels aren't smaller
    pub(crate) fn glyph(&self) -> HardGlyph {
        HardGlyph {
            left: self.left,
            top: self.top,
            width: self.width as u32,
            height: self.height as u32,
            pixels: self.mask.iter().map(|m| *m >= 128).collect(),
        }
    }

    pub(crate) fn new(path: &[Command], scale: i32) -> Self {
        let large = |v: &Vector| Vector::new(v.x * scale as f32, v.y * scale as f32);
        let path: Vec<Command> = path
            .iter()
            .map(|c| match c {
                Command::MoveTo(p) => Command::MoveTo(large(p)),
                Command::LineTo(p) => Command::LineTo(large(p)),
                Command::QuadTo(a, p) => Command::QuadTo(large(a), large(p)),
                Command::CurveTo(a, b, p) => Command::CurveTo(large(a), large(b), large(p)),
                Command::Close => Command::Close,
            })
            .collect();
        let (mask, place) = Mask::new(&path).render();
        Self {
            mask,
            left: place.left,
            top: place.top,
            width: place.width as i32,
            height: place.height as i32,
        }
    }

    /// Of a picture in `width` columns, which is how much of each pixel is covered. That says where edges are within a pixel.
    fn of_alpha(alpha: &[u8], width: u32, scale: f32) -> Self {
        let (wide, high) = (width as i32, (alpha.len() / width.max(1) as usize) as i32);
        let at = |x: i32, y: i32| match x >= 0 && y >= 0 && x < wide && y < high {
            true => f32::from(alpha[(y * wide + x) as usize]),
            false => 0.0,
        };
        let size = [wide, high].map(|v| (v as f32 * scale).ceil() as i32);
        let mask = (0..size[1]).flat_map(|y| {
            (0..size[0]).map(move |x| {
                let [x, y] = [x, y].map(|v| (v as f32 + 0.5) / scale - 0.5);
                let (left, top) = (x.floor(), y.floor());
                let (x, y) = (x - left, y - top);
                let (left, top) = (left as i32, top as i32);
                let row = |y: i32| at(left, y) * (1.0 - x) + at(left + 1, y) * x;
                // A line of one pixel that lies between two is only half in each of them.
                let covered = row(top) * (1.0 - y) + row(top + 1) * y;
                (covered * 1.1).min(255.0) as u8
            })
        });
        let mask: Vec<u8> = mask.collect();
        // Without what is empty at the sides
        let has = |x: i32| (0..size[1]).any(|y| mask[(y * size[0] + x) as usize] >= 128);
        let left = (0..size[0]).find(|x| has(*x)).unwrap_or(0);
        let right = (left..size[0]).rev().find(|x| has(*x)).map_or(left, |x| x + 1);
        let rows = mask.chunks_exact(size[0].max(1) as usize);
        Self {
            mask: rows.flat_map(|row| row[left as usize..right as usize].to_vec()).collect(),
            left,
            top: 0,
            width: right - left,
            height: size[1],
        }
    }

    /// How wide most strokes are, in large pixels. There is none if it is only areas.
    fn stroke(&self, scale: i32) -> Option<f32> {
        let most = scale * 4;
        let mut counts = vec![0; most as usize];
        let mut count = |is_column: bool, lines: i32, until: i32| {
            for line in (scale / 4..lines).step_by((scale / 2) as usize) {
                let point = |at: i32| if is_column { (line, at) } else { (at, line) };
                let mut at = 0;
                while at < until {
                    let (x, y) = point(at);
                    let Some((start, end)) = self.run(x, y, is_column) else {
                        at += 1;
                        continue;
                    };
                    at = end;
                    let (x, y) = point((start + end) / 2);
                    let other = self.run(x, y, !is_column).map_or(0, |(a, b)| b - a);
                    // Only those that go straight down or to the side say how wide they are.
                    if end - start < most && other > (end - start) * 2 {
                        counts[(end - start) as usize] += 1;
                    }
                }
            }
        };
        count(false, self.height, self.left + self.width);
        count(true, self.left + self.width, self.height);
        let near = |at: usize| counts[at.saturating_sub(1)..(at + 2).min(counts.len())].iter().sum::<i32>();
        let best = (1..counts.len()).rev().max_by_key(|at| near(*at))?;
        (near(best) > 0).then(|| best as f32 / scale as f32)
    }

    fn has(&self, x: i32, y: i32) -> bool {
        let (x, y) = (x - self.left, y - self.top);
        let is_in = x >= 0 && y >= 0 && x < self.width && y < self.height;
        is_in && self.mask[(y * self.width + x) as usize] >= 128
    }

    /// From where to where a stroke goes through this point, in its row or column
    fn run(&self, x: i32, y: i32, is_column: bool) -> Option<(i32, i32)> {
        let has = |at: i32| match is_column {
            true => self.has(x, at),
            false => self.has(at, y),
        };
        let at = if is_column { y } else { x };
        if !has(at) {
            return None;
        }
        let start = (0..).map(|i| at - i).find(|i| !has(*i))? + 1;
        let end = (at..).find(|i| !has(*i))?;
        Some((start, end))
    }

    /// Whether the left half is like the right one, as in an A
    fn is_mirrored(&self) -> bool {
        let rows = self.mask.chunks_exact(self.width.max(1) as usize);
        let (mut all, mut different) = (0, 0);
        for row in rows {
            let pairs = row.iter().zip(row.iter().rev());
            all += row.iter().filter(|m| **m >= 128).count();
            different += pairs.filter(|(a, b)| (**a >= 128) != (**b >= 128)).count();
        }
        different * 16 < all
    }

    /// The same letter with strokes that are as wide as they should be instead of `real`, in pixels.
    ///
    /// Hinting has put the outer edges of a letter between pixels, and made all strokes equal. So these stay where they are, and only
    /// the inner ones move, all of them by as much. If each stroke was made of a number of pixels around its middle instead, a stem and
    /// the bar that it meets could be rounded to different sides, and the corner of a B would stick out.
    fn with_strokes(&self, scale: i32, real: f32, (upright, flat): (f32, f32)) -> Fine {
        // With room for what gets wider
        let mut new = Fine {
            mask: vec![0; ((self.width + 2 * scale) * (self.height + 2 * scale)) as usize],
            left: self.left - scale,
            top: self.top - scale,
            width: self.width + 2 * scale,
            height: self.height + 2 * scale,
        };
        for y in self.top..self.top + self.height {
            for x in self.left..self.left + self.width {
                if self.has(x, y) {
                    new.set(x, y, true);
                }
            }
        }
        let one = scale as f32;
        for is_column in [false, true] {
            let wanted = if is_column { flat } else { upright }.round() * one;
            let by = wanted - real * one;
            let (lines, from, size) = match is_column {
                true => (self.left..self.left + self.width, self.top, self.height),
                false => (self.top..self.top + self.height, self.left, self.width),
            };
            for line in lines {
                let point = |at: i32| if is_column { (line, at) } else { (at, line) };
                let mut runs = Vec::new();
                let mut at = from;
                while at < from + size {
                    let (x, y) = point(at);
                    match self.run(x, y, is_column) {
                        Some(run) => {
                            runs.push(run);
                            at = run.1;
                        }
                        None => at += 1,
                    }
                }
                for (i, &(start, end)) in runs.iter().enumerate() {
                    let length = (end - start) as f32;
                    let (x, y) = point((start + end) / 2);
                    let other = self.run(x, y, !is_column).map_or(0, |(a, b)| b - a) as f32;
                    // Slanted ones are in both rows and columns, and get a part of it in each. A dot is like a stroke.
                    let is_dot = length.max(other) < 1.3 * real * one;
                    let part = if is_dot { 1.0 } else { (other / length - 0.5).clamp(0.0, 1.0) };
                    // All that are about as wide as usual get the same width, as one that is only a bit wider could have the middle of
                    // another pixel in it.
                    let is_usual = other > 2.0 * length && (length - real * one).abs() < 0.4 * one;
                    let by = match by < 0.0 {
                        _ if is_usual => wanted - length,
                        // What is thin already, such as the bars of some fonts, or where the arm of an r begins, stays.
                        true => -(length.min(other) - wanted).clamp(0.0, -by),
                        false => (wanted - length).clamp(0.0, by),
                    };
                    let mut by = by * part;
                    // One that is thinner than a pixel could be between the middles of two.
                    if length + by < one && other > 2.0 * length {
                        by = one - length;
                    }
                    if by > 0.0 {
                        // The space to the next ones stays.
                        let before = i.checked_sub(1).map(|i| start - runs[i].1);
                        let after = runs.get(i + 1).map(|next| next.0 - end);
                        let free = before.into_iter().chain(after).min();
                        by = by.min(free.map_or(by, |free| (free as f32 - one).max(0.0)));
                    }
                    // How much of that is at the start: nothing for the first stroke, all for the last one, and if there is only one,
                    // that depends on where it is, so that the upper half of a d is like the lower one.
                    let middle = ((start + end) as f32 / 2.0 - from as f32) / size as f32;
                    let at_start = match (i, runs.len()) {
                        (0, 1) => ((middle - 0.3) / 0.4).clamp(0.0, 1.0),
                        (i, count) if i + 1 == count => 1.0,
                        _ => 0.0,
                    };
                    let first = (by * at_start).round() as i32;
                    let last = by.round() as i32 - first;
                    let (edges, is_on) = match by < 0.0 {
                        true => ((start..start - first).chain(end + last..end), false),
                        false => ((start - first..start).chain(end..end + last), true),
                    };
                    for at in edges {
                        let (x, y) = point(at);
                        new.set(x, y, is_on);
                    }
                }
            }
        }
        new
    }

    fn set(&mut self, x: i32, y: i32, is_on: bool) {
        let (x, y) = (x - self.left, y - self.top);
        if x >= 0 && y >= 0 && x < self.width && y < self.height {
            self.mask[(y * self.width + x) as usize] = if is_on { 255 } else { 0 };
        }
    }

    /// Each pixel whose middle is in the letter
    fn middles(&self, scale: i32) -> HardGlyph {
        let (left, top) = (self.left.div_euclid(scale), self.top.div_euclid(scale));
        let right = (self.left + self.width).div_euclid(scale) + 1;
        let bottom = (self.top + self.height).div_euclid(scale) + 1;
        let middle = |at: i32| at * scale + scale / 2;
        let rows = top..bottom;
        HardGlyph {
            left,
            top,
            width: (right - left) as u32,
            height: (bottom - top) as u32,
            pixels: rows
                .flat_map(|y| (left..right).map(move |x| self.has(middle(x), middle(y))))
                .collect(),
        }
    }

    /// How far the edge of a stroke goes to the right for each row downwards. `x` is the last point that is still in it.
    fn slope(&self, x: i32, y: i32, is_left: bool) -> Option<f32> {
        const ROWS: i32 = 6;
        let out = if is_left { -1 } else { 1 };
        let edge = |y: i32| {
            let limit = ROWS * 3;
            match self.has(x, y) {
                true => (0..limit).map(|i| x + i * out).find(|x| !self.has(*x + out, y)),
                false => (1..limit).map(|i| x - i * out).find(|x| self.has(*x, y)),
            }
        };
        let above = edge(y - ROWS).map(|at| (x - at) as f32 / ROWS as f32);
        let below = edge(y + ROWS).map(|at| (at - x) as f32 / ROWS as f32);
        match (above, below) {
            (Some(a), Some(b)) => Some((a + b) / 2.0),
            (one, other) => one.or(other),
        }
    }
}

/// Strokes have as many pixels as they are wide, wherever they are. If only the pixels whose middle is in the letter were part
/// of it, a stroke of 1.3 pixels would be one or two, and one of 0.9 pixels could be lost.
///
/// An upright one is `real` pixels wide, but should be `upright`, and others `flat`.
fn draw(path: &[Command], size: f32, real: f32, (upright, flat): (f32, f32)) -> HardGlyph {
    let scale = if size > 48.0 { 4 } else { 16 };
    let fine = Fine::new(path, scale);
    if size >= LARGE && upright.min(flat).round() >= 2.0 {
        let mut glyph = fine.with_strokes(scale, real, (upright, flat)).middles(scale);
        // Where it is thin, it can be between the middles of pixels.
        let has = |x: i32, y: i32| {
            let at = |i: i32| scale / 8 + i * scale / 4;
            let points = (0..16).filter(|i| fine.has(x * scale + at(i % 4), y * scale + at(i / 4)));
            points.count() >= 4
        };
        let mut joined = glyph.clone();
        connect(&mut joined, has);
        if joined.parts(true) < glyph.parts(true) && fine.glyph().parts(true) < glyph.parts(true) {
            glyph = joined;
        }
        return glyph;
    }
    draw_fine(&fine, scale, real, (upright, flat))
}

/// A symbol in one color, such as a magnifying glass, from a picture of it with `width` columns of pixels that say how much of each
/// is covered. It is made `scale` times as large. `left` and `top` are from the corner of the picture.
pub fn symbol(alpha: &[u8], width: u32, scale: f32) -> HardGlyph {
    const FINE: i32 = 16;
    let fine = Fine::of_alpha(alpha, width, scale * FINE as f32);
    let real = fine.stroke(FINE).unwrap_or(1.0);
    let wide = real.round().max(1.0);
    let glyph = draw_fine(&fine, FINE, real, (wide, wide));
    match fine.is_mirrored() {
        true => mirror(glyph),
        false => glyph,
    }
}

fn draw_fine(fine: &Fine, scale: i32, real: f32, (upright, flat): (f32, f32)) -> HardGlyph {
    let (left, top) = (fine.left.div_euclid(scale) - 1, fine.top.div_euclid(scale) - 1);
    let right = (fine.left + fine.width).div_euclid(scale) + 2;
    let bottom = (fine.top + fine.height).div_euclid(scale) + 2;
    let (width, height) = (right - left, bottom - top);
    let mut glyph = HardGlyph {
        left,
        top,
        width: width as u32,
        height: height as u32,
        pixels: vec![false; (width * height) as usize],
    };
    let half = scale / 2;
    // Which pixels are of slanted strokes
    let mut slanted = vec![false; glyph.pixels.len()];
    for (is_column, is_rest) in [(false, false), (true, false), (false, true), (true, true)] {
        let stem = if is_column { flat } else { upright };
        let usual = stem.round().max(1.0);
        // How wide a stroke is that is this long in a row and a column. Straight across, slanted ones seem to be wider than they
        // are, so thin ones would have two pixels next to strokes with one, such as in an N. In bold text, they need these.
        let thickness = |length: i32, other: i32| {
            let (length, other) = (length as f32 / scale as f32, other as f32 / scale as f32);
            match usual < 2.0 && other > 0.0 {
                true => length * other / length.hypot(other),
                false => length,
            }
        };
        let is_stroke =
            |length: i32, other: i32| thickness(length, other) < (real.round().max(1.0).max(usual) + 0.9).max(real + 0.8);
        // From which pixel to which a stroke goes
        let pixels = |start: i32, end: i32, other: i32| {
            let length = thickness(end - start, other) + stem - real;
            // Hinting can make slanted ones wider than upright ones, so if those have one pixel, all have.
            let count = match usual < 2.0 || (length - stem).abs() < 0.35 {
                true => usual,
                false => length.round().max(1.0),
            };
            let first = ((start + end) as f32 / 2.0 / scale as f32 - count / 2.0 + 0.01).round() as i32;
            first..first + count as i32
        };
        let (lines, from, until) = match is_column {
            true => (left..right, fine.top, fine.top + fine.height),
            false => (top..bottom, fine.left, fine.left + fine.width),
        };
        for line in lines {
            let middle = line * scale + half;
            let point = |at: i32| if is_column { (middle, at) } else { (at, middle) };
            let mut at = from;
            while at < until {
                let (x, y) = point(at);
                let Some((start, end)) = fine.run(x, y, is_column) else {
                    at += 1;
                    continue;
                };
                at = end;
                let (x, y) = point((start + end) / 2);
                let other = fine.run(x, y, !is_column).map_or(0, |(a, b)| b - a);
                let length = end - start;
                let index = |at: i32| {
                    let (x, y) = if is_column { (line, at) } else { (at, line) };
                    let is_in = x >= left && x < right && y >= top && y < bottom;
                    is_in.then_some(((y - top) * width + x - left) as usize)
                };
                if is_rest {
                    // Where a stroke turns from one direction to the other, it can be missing in both.
                    let mut all = start.div_euclid(scale)..=(end - 1).div_euclid(scale);
                    let is_there = all.any(|i| index(i).is_some_and(|i| glyph.pixels[i]));
                    // The side of an upright stroke that reaches into the next column isn't missing there.
                    let is_turning = length < 2 * other;
                    if is_stroke(length, other) && length > half && is_turning && !is_there {
                        for i in pixels(start, end, other).filter_map(index) {
                            glyph.pixels[i] = true;
                        }
                    }
                    continue;
                }
                let mut set = |at: i32| {
                    if let Some(i) = index(at) {
                        glyph.pixels[i] = true;
                    }
                };
                if usual < 2.0 && !is_column {
                    let edges = [(start, true), (end - 1, false)];
                    let slopes = edges.map(|(at, is_left)| fine.slope(at, middle, is_left));
                    if slopes.iter().flatten().any(|s| (0.1..1.5).contains(&s.abs())) {
                        let all = start.div_euclid(scale)..=(end - 1).div_euclid(scale);
                        all.filter_map(index).for_each(|i| slanted[i] = true);
                    }
                }
                // Where two steep strokes meet, as in a V, each goes on as it was until they are one.
                if usual < 2.0 && !is_column {
                    let slopes = [fine.slope(start, middle, true), fine.slope(end - 1, middle, false)];
                    if let [Some(a), Some(b)] = slopes
                        && a.abs().max(b.abs()) < 1.5
                        && (a - b).abs() > 0.15
                    {
                        let [wide_a, wide_b] = [a, b].map(|slope| real * slope.hypot(1.0) * scale as f32);
                        let (a_at, b_at) = (start as f32 + wide_a / 2.0, end as f32 - wide_b / 2.0);
                        let is_wider = length as f32 > wide_a.max(wide_b) + 0.1 * scale as f32;
                        if is_wider && length as f32 <= wide_a + wide_b + half as f32 {
                            let pixel = |at: f32| (at / scale as f32).floor() as i32;
                            if b_at - a_at >= 1.5 * scale as f32 {
                                set(pixel(a_at));
                                set(pixel(b_at));
                            } else if a.abs() < 0.05 {
                                set(pixel(a_at));
                            } else if b.abs() < 0.05 {
                                set(pixel(b_at));
                            } else {
                                set(pixel((a_at + b_at) / 2.0));
                            }
                            continue;
                        }
                    }
                }
                // Where another stroke joins an upright or flat one, both seem to be one that is wider. But that one still has its
                // straight edge.
                let width = (real * scale as f32).round() as i32;
                if usual < 2.0 && length as f32 > (real + 0.35) * scale as f32 {
                    let edges = [-scale, scale].map(|by| {
                        let inside = [start + half, end - half].map(|at| {
                            let (x, y) = point(at);
                            let (x, y) = if is_column { (x + by, y) } else { (x, y + by) };
                            fine.run(x, y, is_column)
                        });
                        let is_same = |a: i32, b: i32| (a - b).abs() <= scale / 16;
                        let is_left = inside[0].is_some_and(|(a, _)| is_same(a, start));
                        let is_right = inside[1].is_some_and(|(_, b)| is_same(b, end));
                        (is_left, is_right)
                    });
                    let is_left = edges[0].0 || edges[1].0;
                    let is_right = edges[0].1 || edges[1].1;
                    // Both are those of a stroke that is just wider, which is for below.
                    if is_left != is_right {
                        let (from, to) = match is_left {
                            true => (start, start + width),
                            false => (end - width, end),
                        };
                        pixels(from, to, 0).for_each(&mut set);
                        continue;
                    }
                }
                // Strokes are only drawn across, so those that are rather flat are for the columns.
                let is_across = length < other || (length == other && !is_column);
                if is_stroke(length, other) && is_across {
                    pixels(start, end, other).for_each(&mut set);
                } else if !is_column {
                    // Where it is no stroke in any direction, such as where two meet
                    for i in start.div_euclid(scale)..=end.div_euclid(scale) {
                        let across = fine.run(i * scale + half, middle, true);
                        if across.is_some_and(|(a, b)| !is_stroke(b - a, length)) {
                            set(i);
                        }
                    }
                }
            }
        }
    }
    connect(&mut glyph, |x, y| fine.has(x * scale + half, y * scale + half));
    if upright.round() < 2.0 {
        let covered = |x: i32, y: i32| {
            let rows = (0..scale).map(|row| {
                let all = (0..scale).filter(|at| fine.has(x * scale + at, y * scale + row));
                all.count()
            });
            rows.sum()
        };
        thin(&mut glyph, &slanted, covered);
    }
    glyph
}

/// Takes pixels away where slanted strokes of one pixel come so close to each other that there are four in a square, as at the
/// tips of a V. Those closest to the tip go first. `covered` says how much of a pixel is in the letter.
fn thin(glyph: &mut HardGlyph, slanted: &[bool], covered: impl Fn(i32, i32) -> usize) {
    let (width, height) = (glyph.width as i32, glyph.height as i32);
    let corners = |x: i32, y: i32| [(x, y), (x + 1, y), (x, y + 1), (x + 1, y + 1)];
    let index = |(x, y): (i32, i32)| (y * width + x) as usize;
    loop {
        let count =
            |(x, y): (i32, i32)| around(glyph, x, y).iter().filter(|is_on| **is_on).count();
        let squares = (0..height - 1).flat_map(|y| (0..width - 1).map(move |x| corners(x, y)));
        let squares = squares.filter(|square| {
            square.iter().all(|at| glyph.pixels[index(*at)])
                && square.iter().filter(|at| slanted[index(**at)]).count() >= 3
                // What is that large is an area, such as a dot.
                && !square.iter().any(|at| count(*at) == 8)
                // A dot of its own
                && !square.iter().all(|at| count(*at) == 3)
        });
        let least = squares
            .flatten()
            .filter(|(x, y)| !is_link(glyph, *x, *y))
            .min_by_key(|(x, y)| (count((*x, *y)), covered(glyph.left + x, glyph.top + y)));
        let Some(at) = least else {
            break;
        };
        glyph.pixels[index(at)] = false;
    }
}

/// Hinting and rounding can make a V or an O different on both sides. This gives both the same half, if the letter is as good
/// with that. It can also be a pixel less wide, so that there is one in the middle, such as for the stem of a T.
fn mirror(glyph: HardGlyph) -> HardGlyph {
    let (width, height) = (glyph.width as usize, glyph.height as usize);
    let columns = (0..width).filter(|x| (0..height).any(|y| glyph.pixels[y * width + x]));
    let (Some(first), Some(last)) = (columns.clone().min(), columns.max()) else {
        return glyph;
    };
    let is_same = |x: usize| {
        (0..height).all(|y| glyph.pixels[y * width + x] == glyph.pixels[y * width + first + last - x])
    };
    if (first..=last).all(is_same) {
        return glyph;
    }
    let with = |(first, last): (usize, usize), is_left: bool| {
        let mut new = glyph.clone();
        new.pixels.fill(false);
        for (y, x) in (0..height).flat_map(|y| (first..=last).map(move |x| (y, x))) {
            let other = first + last - x;
            let from = if is_left { x.min(other) } else { x.max(other) };
            new.pixels[y * width + x] = glyph.pixels[y * width + from];
        }
        new
    };
    // How many pixels are in squares of four
    let lumps = |glyph: &HardGlyph| {
        let has = |i: usize| glyph.pixels.get(i).is_some_and(|is_on| *is_on);
        let squares = (0..glyph.pixels.len())
            .filter(|i| i % width + 1 < width)
            .filter(|i| [*i, i + 1, i + width, i + width + 1].into_iter().all(has));
        squares.count()
    };
    let (parts, lumpy) = ([true, false].map(|is_ink| glyph.parts(is_ink)), lumps(&glyph));
    let ink = glyph.pixels.iter().filter(|is_on| **is_on).count();
    let different = |new: &HardGlyph| {
        let pairs = new.pixels.iter().zip(&glyph.pixels);
        pairs.filter(|(a, b)| a != b).count()
    };
    // A half without the stroke in the middle must not become both.
    let rows = |glyph: &HardGlyph| -> Vec<bool> {
        let rows = glyph.pixels.chunks_exact(width);
        rows.map(|row| row.contains(&true)).collect()
    };
    let has_rows = rows(&glyph);
    // Nor must the middle stroke of a Ш get lost.
    let strokes = |glyph: &HardGlyph| -> Vec<usize> {
        let rows = glyph.pixels.chunks_exact(width);
        let count = |row: &[bool]| row.chunk_by(|a, b| a == b).filter(|run| run[0]).count();
        rows.map(count).collect()
    };
    let own_strokes = strokes(&glyph);
    let has_strokes = |new: &HardGlyph| {
        let new = strokes(new);
        let other = new.iter().zip(&own_strokes).filter(|(a, b)| a != b).count();
        other * 4 <= has_rows.iter().filter(|has| **has).count()
    };
    let best = [(first, last), (first, last.saturating_sub(1)), (first + 1, last)]
        .into_iter()
        .filter(|(first, last)| first <= last)
        .flat_map(|all| [with(all, true), with(all, false)])
        .filter(|new| rows(new) == has_rows && has_strokes(new))
        .filter(|new| [true, false].map(|is_ink| new.parts(is_ink)) == parts)
        .filter(|new| lumps(new) <= lumpy)
        // Small signs such as * would be others with that.
        .filter(|new| different(new) * 5 < 2 * ink)
        .min_by_key(different);
    best.unwrap_or(glyph)
}

/// Which of the pixels around this one are set, against the clock from the one on the right
fn around(glyph: &HardGlyph, x: i32, y: i32) -> [bool; 8] {
    const AROUND: [(i32, i32); 8] =
        [(1, 0), (1, -1), (0, -1), (-1, -1), (-1, 0), (-1, 1), (0, 1), (1, 1)];
    let (width, height) = (glyph.width as i32, glyph.height as i32);
    AROUND.map(|(dx, dy)| {
        let (x, y) = (x + dx, y + dy);
        let is_there = x >= 0 && y >= 0 && x < width && y < height;
        is_there && glyph.pixels[(y * width + x) as usize]
    })
}

/// Whether parts of the letter only meet in this pixel
fn is_link(glyph: &HardGlyph, x: i32, y: i32) -> bool {
    let has = around(glyph, x, y);
    let parts = (0..4).filter(|i| {
        let [a, b, c] = [0, 1, 2].map(|by| has[(i * 2 + by) % 8]);
        !a && (b || c)
    });
    parts.count() != 1
}

/// Adds what is needed so that a letter hangs together like the real one. `is_in` says whether the middle of a pixel is in it.
fn connect(glyph: &mut HardGlyph, is_in: impl Fn(i32, i32) -> bool) {
    let (width, height) = (glyph.width as i32, glyph.height as i32);
    let mut extra = Vec::new();
    for y in 0..height {
        for x in 0..width {
            let pixel = &mut glyph.pixels[(y * width + x) as usize];
            if !*pixel && is_in(glyph.left + x, glyph.top + y) {
                *pixel = true;
                extra.push((x, y));
            }
        }
    }
    // All of these go again, except for those without which something would come apart.
    loop {
        let before = extra.len();
        extra.retain(|(x, y)| {
            let is_needed = is_link(glyph, *x, *y);
            if !is_needed {
                glyph.pixels[(y * width + x) as usize] = false;
            }
            is_needed
        });
        if extra.len() == before {
            break;
        }
    }
}
