//! BYO/OS: letters for screens that only have a few colors, such as e-ink in black and white. Each pixel is part of a letter
//! or not, so strokes have to be right at pixels, and can't be lost or twice as wide because of where they happen to be.

use skrifa::instance::{LocationRef, NormalizedCoord, Size};
use skrifa::outline::{
    DrawSettings, Engine, GlyphStyles, HintingInstance, HintingOptions, OutlinePen, Target,
};
use skrifa::raw::TableProvider;
use skrifa::{FontRef, GlyphId, MetadataProvider, Tag};
use swash::zeno::{Command, Mask, PathBuilder, Vector};

/// How many sizes of fonts are kept
const KEPT: usize = 16;

/// What was found out about fonts
#[derive(Default)]
pub struct HardCx {
    styles: Vec<((u64, u32), GlyphStyles)>,
    sizes: Vec<(Key, Hinter)>,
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
}

/// A letter whose pixels are all or nothing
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
        (data, id, index): (&[u8], u64, u32),
        size: f32,
        coords: &[i16],
        glyph: u16,
    ) -> Option<HardGlyph> {
        let font = FontRef::from_index(data, index).ok()?;
        let location: Vec<_> = coords.iter().map(|c| NormalizedCoord::from_bits(*c)).collect();
        let plain = outline(&font, size, &location, None, glyph.into())?;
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
                let hinter = self.hinter(&font, &key, size, &location);
                self.sizes.push((key, hinter));
                self.sizes.len() - 1
            }
        };
        let hinter = &self.sizes[at].1;
        // Fonts that are made of pixels are right already.
        let instance = hinter.instance.as_ref().filter(|_| !is_of_pixels(&plain));
        let hinted = instance.and_then(|i| outline(&font, size, &location, Some(i), glyph.into()));
        Some(draw(&hinted.unwrap_or(plain), size, hinter.stem))
    }

    fn hinter(
        &mut self,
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
        let stem = ['l', 'I', 'H'].into_iter().find_map(|c| {
            let glyph = font.charmap().map(c)?;
            let path = outline(font, size, location, None, glyph)?;
            let fine = Fine::new(&path, 16);
            let middle = fine.top + fine.height / 2;
            let (start, end) = (0..fine.width).find_map(|x| fine.run(fine.left + x, middle, false))?;
            Some((end - start) as f32 / 16.0)
        });
        Hinter {
            instance,
            stem: stem.unwrap_or(size / 14.0),
        }
    }
}

fn outline(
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

fn is_of_pixels(path: &[Command]) -> bool {
    let is_whole = |v: &Vector| (v.x - v.x.round()).abs() < 0.02 && (v.y - v.y.round()).abs() < 0.02;
    path.iter().all(|c| match c {
        Command::MoveTo(p) | Command::LineTo(p) => is_whole(p),
        Command::Close => true,
        _ => false,
    })
}

/// A letter in pixels that are much smaller, `scale` of them for each
struct Fine {
    mask: Vec<u8>,
    left: i32,
    top: i32,
    width: i32,
    height: i32,
}

impl Fine {
    fn new(path: &[Command], scale: i32) -> Self {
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
fn draw(path: &[Command], size: f32, stem: f32) -> HardGlyph {
    let scale = if size > 48.0 { 4 } else { 16 };
    let fine = Fine::new(path, scale);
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
    let is_stroke = |length: i32, other: i32| thickness(length, other) < (usual + 0.9).max(stem + 0.8);
    // From which pixel to which a stroke goes
    let pixels = |start: i32, end: i32, other: i32| {
        let length = thickness(end - start, other);
        // Hinting can make slanted ones wider than upright ones, so if those have one pixel, all have.
        let count = match usual < 2.0 || (length - stem).abs() < 0.35 {
            true => usual,
            false => length.round().max(1.0),
        };
        let first = ((start + end) as f32 / 2.0 / scale as f32 - count / 2.0 + 0.01).round() as i32;
        first..first + count as i32
    };
    let half = scale / 2;
    // Which pixels are of slanted strokes
    let mut slanted = vec![false; glyph.pixels.len()];
    for (is_column, is_rest) in [(false, false), (true, false), (false, true), (true, true)] {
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
                    if is_stroke(length, other) && length > half && !is_there {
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
                        let [wide_a, wide_b] = [a, b].map(|slope| stem * slope.hypot(1.0) * scale as f32);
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
                let width = (stem * scale as f32).round() as i32;
                if usual < 2.0 && length as f32 > (stem + 0.35) * scale as f32 {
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
    if usual < 2.0 {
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
