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
    let is_stroke = |length: i32| (length as f32 / scale as f32) < usual + 0.9;
    // From which pixel to which a stroke goes
    let pixels = |start: i32, end: i32| {
        let length = (end - start) as f32 / scale as f32;
        let count = match (length - stem).abs() < 0.35 {
            true => usual,
            false => length.round().max(1.0),
        };
        let first = ((start + end) as f32 / 2.0 / scale as f32 - count / 2.0 + 0.01).round() as i32;
        first..first + count as i32
    };
    let half = scale / 2;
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
                    if is_stroke(length) && length > half && !is_there {
                        for i in pixels(start, end).filter_map(index) {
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
                // Strokes are only drawn across, so those that are rather flat are for the columns.
                let is_across = length < other || (length == other && !is_column);
                if is_stroke(length) && is_across {
                    pixels(start, end).for_each(&mut set);
                } else if !is_column {
                    // Where it is no stroke in any direction, such as where two meet
                    for i in start.div_euclid(scale)..=end.div_euclid(scale) {
                        let across = fine.run(i * scale + half, middle, true);
                        if across.is_some_and(|(a, b)| !is_stroke(b - a)) {
                            set(i);
                        }
                    }
                }
            }
        }
    }
    glyph
}
