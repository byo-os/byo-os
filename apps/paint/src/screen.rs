//! The part of a picture that one sees, drawn into memory that the compositor shows, see `BUFFERS.md`.
//!
//! It has as many pixels as the screen, so that those of the picture stay sharp however large they are. There is a
//! bit more than one sees, and it scrolls with the rest. So nothing has to be drawn again for each step.

use std::io;
use std::time::{Duration, Instant};

use byo::Prop;
#[cfg(not(target_os = "wasi"))]
use byo::memory::Shared;
use byo_kit::out::val;
#[cfg(not(target_os = "wasi"))]
use memmap2::{MmapMut, MmapOptions};

use crate::pixels::{Area, Image, mix};
use crate::raster;

/// What is around the picture at least, in logical pixels
pub const MARGIN: f64 = 24.0;
/// How much more is drawn at each side, in logical pixels
const MORE: f64 = 192.0;
/// Graphics cards have no larger pictures.
const LARGEST: i32 = 8192;
/// If nobody has read the last picture for so long, nobody will.
const PATIENCE: Duration = Duration::from_secs(1);
/// So much memory is kept while the compositor may still read it.
const KEPT: usize = 4;

/// From how large pixels on they can have lines between them
pub const GRID: f64 = 6.0;

pub const ZOOMS: [f64; 14] = [
    0.125, 0.25, 0.5, 0.75, 1.0, 1.5, 2.0, 3.0, 4.0, 6.0, 8.0, 12.0, 20.0, 32.0,
];

/// How the picture is looked at. All lengths are in logical pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Lens {
    /// How large a pixel of the picture is
    pub zoom: f64,
    /// How many pixels of the screen there are for a logical one, which is a whole number
    pub scale: f64,
    /// How large the window is around it, and where it is
    pub space: (f64, f64),
    pub scroll: (f64, f64),
    /// What is to the left of the picture, and above it
    pub margin: (f64, f64),
}

impl Default for Lens {
    fn default() -> Self {
        Self {
            zoom: 1.0,
            scale: 1.0,
            space: (0.0, 0.0),
            scroll: (0.0, 0.0),
            margin: (MARGIN, MARGIN),
        }
    }
}

impl Lens {
    /// How many pixels of the screen one of the picture has
    fn ratio(&self) -> f64 {
        self.zoom * self.scale
    }

    /// The whole picture, in pixels of the screen
    fn whole(&self, image: &Image) -> Area {
        let side = |n: u32| (f64::from(n) * self.ratio()).round().max(1.0) as i32;
        Area::new(0, 0, side(image.width), side(image.height))
    }

    /// The part that one sees, with so much around it
    fn seen(&self, image: &Image, more: f64) -> Area {
        let side = |scroll: f64, space: f64, margin: f64| {
            let from = scroll - margin - more;
            (from * self.scale, (from + space + 2.0 * more) * self.scale)
        };
        let (left, right) = side(self.scroll.0, self.space.0, self.margin.0);
        let (top, bottom) = side(self.scroll.1, self.space.1, self.margin.1);
        let seen = Area::around(left, top, right, bottom);
        seen.common(&self.whole(image))
    }

    /// Where something in the view is in the picture, in pixels
    pub fn point(&self, (x, y): (f64, f64)) -> (f64, f64) {
        (
            (x - self.margin.0) / self.zoom,
            (y - self.margin.1) / self.zoom,
        )
    }

    /// And back
    pub fn place(&self, (x, y): (f64, f64)) -> (f64, f64) {
        (x * self.zoom + self.margin.0, y * self.zoom + self.margin.1)
    }

    /// The next larger or smaller size
    pub fn next(&self, is_in: bool) -> f64 {
        let next = match is_in {
            true => ZOOMS.into_iter().find(|zoom| *zoom > self.zoom * 1.01),
            false => ZOOMS
                .into_iter()
                .rev()
                .find(|zoom| *zoom < self.zoom / 1.01),
        };
        next.unwrap_or(self.zoom)
    }

    /// Where to scroll to with another size, so that a point of the picture stays where it is. `None` is what is in the
    /// middle.
    pub fn scroll_for(&self, zoom: f64, point: Option<(f64, f64)>) -> (f64, f64) {
        let middle = (
            self.scroll.0 + self.space.0 / 2.0,
            self.scroll.1 + self.space.1 / 2.0,
        );
        let point = point.unwrap_or_else(|| self.point(middle));
        let old = self.place(point);
        let new = Self { zoom, ..*self }.place(point);
        let side = |scroll: f64, old: f64, new: f64| (scroll + new - old).max(0.0);
        (
            side(self.scroll.0, old.0, new.0),
            side(self.scroll.1, old.1, new.1),
        )
    }

    /// Have the picture in the middle, if there is more space than it needs.
    pub fn center(&mut self, (width, height): (u32, u32)) {
        let side = |space: f64, size: u32| {
            let rest = space - f64::from(size) * self.zoom;
            (rest / 2.0).floor().max(MARGIN)
        };
        self.margin = (side(self.space.0, width), side(self.space.1, height));
    }

    /// The size at which all of the picture can be seen
    pub fn fit(&self, (width, height): (u32, u32)) -> f64 {
        let side = |space: f64, size: u32| (space - 2.0 * MARGIN) / f64::from(size);
        let zoom = side(self.space.0, width).min(side(self.space.1, height));
        zoom.clamp(ZOOMS[0], 1.0)
    }
}

/// A line around what is selected
#[derive(Debug, Clone, PartialEq)]
pub enum Line {
    Around(Area),
    /// Drawn by hand, in pixels of the picture
    Through(Vec<(f64, f64)>),
}

impl Line {
    /// In pixels of the screen
    fn points(&self, ratio: f64) -> Vec<(i32, i32)> {
        let at = |n: f64| (n * ratio).round().clamp(-1e6, 1e6) as i32;
        match self {
            Self::Around(area) => {
                let (left, top) = (at(area.left.into()), at(area.top.into()));
                let (right, bottom) = (at(area.right.into()) - 1, at(area.bottom.into()) - 1);
                vec![
                    (left, top),
                    (right, top),
                    (right, bottom),
                    (left, bottom),
                    (left, top),
                ]
            }
            Self::Through(points) => {
                let place = |(x, y): &(f64, f64)| (at(*x), at(*y));
                points.iter().chain(points.first()).map(place).collect()
            }
        }
    }

    fn area(&self, ratio: f64, thick: i32) -> Area {
        let points = self.points(ratio);
        let all = points.iter().map(|point| Area::between(*point, *point));
        all.fold(Area::default(), |sum, one| sum.with(&one))
            .grown(thick)
    }
}

/// How it is drawn
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Look {
    pub has_grid: bool,
    pub lines: Vec<Line>,
}

struct Canvas {
    #[cfg(target_os = "wasi")]
    pixels: Vec<u8>,
    #[cfg(not(target_os = "wasi"))]
    memory: Shared,
    #[cfg(not(target_os = "wasi"))]
    pixels: MmapMut,
}

impl Canvas {
    #[cfg(target_os = "wasi")]
    fn new(area: Area) -> io::Result<Self> {
        let length = area.count() * 4;
        if length > 64 * 1024 * 1024 {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        Ok(Self {
            pixels: vec![0; length],
        })
    }

    #[cfg(not(target_os = "wasi"))]
    fn new(area: Area) -> io::Result<Self> {
        let length = area.count() * 4;
        if length == 0 {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let memory = Shared::new(length as u64)?;
        // SAFETY: Nobody makes it smaller.
        let pixels = unsafe { MmapOptions::new().len(length).map_mut(memory.file())? };
        Ok(Self { memory, pixels })
    }
}

/// What to tell the compositor
#[derive(Debug, PartialEq)]
pub enum News {
    /// Other memory, and where the picture is in the view: left, top, width and height
    Memory(Vec<Prop>, [f64; 4]),
    /// Something else in the same
    Frame(Vec<Prop>),
}

#[derive(Default)]
pub struct Screen {
    #[cfg(target_os = "wasi")]
    pub uploaded: Option<byo_kit::out::Image>,
    canvas: Option<Canvas>,
    /// What others may still read, and up to which frame
    old: Vec<(u64, Canvas)>,
    frame: u64,
    released: u64,
    drawn: Option<Instant>,
    /// What is in the memory, in pixels of the screen
    part: Area,
    /// For which size
    ratio: f64,
    whole: Area,
    margin: (f64, f64),
    look: Look,
    dirty: Area,
}

impl Screen {
    // WASIX has no compositor-visible file descriptor. Send the visible
    // region as a Kitty upload and release the copy immediately.
    #[cfg(target_os = "wasi")]
    pub fn upload(&mut self, out: &byo_kit::out::SharedOut) -> Prop {
        let mut rgba = self.canvas.as_ref().unwrap().pixels.clone();
        for pixel in rgba.chunks_exact_mut(4) {
            pixel.swap(0, 2);
        }
        let picture = byo_kit::icons::Picture {
            rgba,
            width: self.part.width() as u32,
            height: self.part.height() as u32,
        };
        let mut out = out.lock();
        if let Some(old) = self.uploaded.take() {
            out.forget(old);
        }
        let id = out.upload(&picture);
        let prop = id.prop("background-image");
        self.uploaded = Some(id);
        self.release(self.frame);
        prop
    }

    /// All up to this frame was read.
    pub fn release(&mut self, frame: u64) {
        self.released = self.released.max(frame);
        self.old.retain(|(old, _)| *old > frame);
    }

    /// Whether the compositor has something of it
    pub fn is_there(&self) -> bool {
        self.canvas.is_some()
    }

    /// Draw what is different. `changed` is that in pixels of the picture.
    pub fn update(
        &mut self,
        now: Instant,
        lens: &Lens,
        image: &Image,
        changed: Area,
        look: Look,
    ) -> io::Result<Option<News>> {
        if lens.space.0 < 1.0 || lens.space.1 < 1.0 {
            return Ok(None);
        }
        let ratio = lens.ratio();
        let whole = lens.whole(image);
        let needed = lens.seen(image, 0.0);
        let is_there = self.canvas.is_some()
            && self.margin == lens.margin
            && self.part.with(&needed) == self.part;
        if !is_there || self.ratio != ratio || self.whole != whole {
            return self.start_over(now, lens, image, look).map(Some);
        }
        if !changed.is_empty() {
            let at = |n: i32| f64::from(n) * ratio;
            let (left, top) = (at(changed.left) - 1.0, at(changed.top) - 1.0);
            let (right, bottom) = (at(changed.right) + 1.0, at(changed.bottom) + 1.0);
            self.dirty = self.dirty.with(&Area::around(left, top, right, bottom));
        }
        if look != self.look {
            if look.has_grid != self.look.has_grid {
                self.dirty = self.part;
            }
            let thick = lens.scale as i32;
            if look.lines != self.look.lines {
                for line in look.lines.iter().chain(&self.look.lines) {
                    self.dirty = self.dirty.with(&line.area(ratio, thick));
                }
            }
            self.look = look;
        }
        self.dirty = self.dirty.common(&self.part);
        if self.dirty.is_empty() {
            self.dirty = Area::default();
            return Ok(None);
        }
        let is_read = self.released >= self.frame;
        let is_late = self
            .drawn
            .is_none_or(|drawn| now.duration_since(drawn) > PATIENCE);
        if !is_read && !is_late {
            return Ok(None);
        }
        let dirty = std::mem::take(&mut self.dirty);
        if let Some(canvas) = &mut self.canvas {
            draw(
                &mut canvas.pixels,
                self.part,
                dirty,
                image,
                lens,
                &self.look,
            );
        }
        self.frame += 1;
        self.drawn = Some(now);
        let there = dirty.moved(-self.part.left, -self.part.top);
        let damage = format!(
            "{} {} {} {}",
            there.left,
            there.top,
            there.width(),
            there.height()
        );
        Ok(Some(News::Frame(vec![
            val("frame", self.frame.to_string()),
            val("damage", damage),
        ])))
    }

    /// Draw another part, or in another size, into other memory.
    fn start_over(
        &mut self,
        now: Instant,
        lens: &Lens,
        image: &Image,
        look: Look,
    ) -> io::Result<News> {
        let whole = lens.whole(image);
        let mut part = lens.seen(image, MORE);
        if part.width() > LARGEST || part.height() > LARGEST {
            part = lens.seen(image, 0.0);
        }
        if part.is_empty() {
            // Only the space around it can be seen.
            part = Area::new(0, 0, 1, 1);
        }
        part.right = part.right.min(part.left + LARGEST);
        part.bottom = part.bottom.min(part.top + LARGEST);
        let mut canvas = Canvas::new(part)?;
        draw(&mut canvas.pixels, part, part, image, lens, &look);
        let old = self.canvas.replace(canvas);
        self.old.extend(old.map(|old| (self.frame, old)));
        let first = self.old.len().saturating_sub(KEPT);
        self.old.drain(..first);
        self.frame += 1;
        self.drawn = Some(now);
        self.part = part;
        self.ratio = lens.ratio();
        self.whole = whole;
        self.margin = lens.margin;
        self.look = look;
        self.dirty = Area::default();
        let props = vec![
            #[cfg(not(target_os = "wasi"))]
            self.canvas
                .as_ref()
                .map_or_else(|| val("path", ""), |c| c.memory.prop()),
            val("width", part.width().to_string()),
            val("height", part.height().to_string()),
            val("stride", (part.width() * 4).to_string()),
            val("format", "xrgb8888"),
            val("frame", self.frame.to_string()),
        ];
        let place = |n: i32| f64::from(n) / lens.scale;
        let rect = [
            lens.margin.0 + place(part.left),
            lens.margin.1 + place(part.top),
            place(part.width()),
            place(part.height()),
        ];
        Ok(News::Memory(props, rect))
    }
}

/// Which pixels of the picture are in one of the screen: the first, and how many are looked at
struct Samples {
    ratio: f64,
    count: i32,
    last: i32,
}

impl Samples {
    fn new(ratio: f64, side: u32) -> Self {
        Self {
            ratio,
            count: ((1.0 / ratio).ceil() as i32).clamp(1, 4),
            last: side as i32 - 1,
        }
    }

    fn at(&self, pixel: i32, sample: i32) -> i32 {
        let inside = (f64::from(sample) + 0.5) / f64::from(self.count);
        ((f64::from(pixel) + inside) / self.ratio)
            .floor()
            .clamp(0.0, self.last.into()) as i32
    }
}

/// `part` is what is in `pixels`, and `dirty` what to draw of it, both in pixels of the screen.
fn draw(pixels: &mut [u8], part: Area, dirty: Area, image: &Image, lens: &Lens, look: &Look) {
    let ratio = lens.ratio();
    let across = Samples::new(ratio, image.width);
    let down = Samples::new(ratio, image.height);
    let columns: Vec<i32> = (dirty.left..dirty.right)
        .flat_map(|x| (0..across.count).map(move |i| (x, i)))
        .map(|(x, i)| across.at(x, i))
        .collect();
    let count = across.count as usize;
    let mut sums = vec![[0_u32; 4]; dirty.width() as usize];
    let square = (lens.scale * 8.0).max(1.0) as i32;
    let start = |x: i32, y: i32| {
        ((y - part.top) as usize * part.width() as usize + (x - part.left) as usize) * 4
    };
    for y in dirty.top..dirty.bottom {
        sums.fill([0; 4]);
        for i in 0..down.count {
            let row = image.index(0, down.at(y, i));
            for (sum, columns) in sums.iter_mut().zip(columns.chunks_exact(count)) {
                for x in columns {
                    let color = image.pixels[row + *x as usize];
                    let alpha = u32::from(color[3]);
                    (0..3).for_each(|i| sum[i] += u32::from(color[i]) * alpha);
                    sum[3] += alpha;
                }
            }
        }
        let samples = (across.count * down.count) as u32;
        let first = start(dirty.left, y);
        let line = &mut pixels[first..first + dirty.width() as usize * 4];
        for ((x, sum), pixel) in (dirty.left..).zip(&sums).zip(line.chunks_exact_mut(4)) {
            let alpha = sum[3];
            let mut color = match alpha {
                0 => [0; 4],
                _ => [
                    (sum[0] / alpha) as u8,
                    (sum[1] / alpha) as u8,
                    (sum[2] / alpha) as u8,
                    (alpha / samples) as u8,
                ],
            };
            if color[3] != 255 {
                let is_dark = (x / square + y / square) % 2 == 1;
                let behind = if is_dark {
                    [214, 214, 214, 255]
                } else {
                    [255; 4]
                };
                color = mix(behind, color, 255);
            }
            let is_line = |n: i32| {
                let near = f64::from(n) / ratio;
                n > 0 && near.floor() != (f64::from(n - 1) / ratio).floor()
            };
            if look.has_grid && lens.zoom >= GRID && (is_line(x) || is_line(y)) {
                color = mix(color, [128, 128, 128, 255], 110);
            }
            let [r, g, b, _] = color;
            pixel.copy_from_slice(&[b, g, r, 255]);
        }
    }
    // White and black by turns, so that one sees it on everything
    let thick = (lens.scale as i32).max(1);
    let near = dirty.grown(thick);
    for line in &look.lines {
        let mut far = 0_usize;
        for pair in line.points(ratio).windows(2) {
            let whole = Area::between(pair[0], pair[1]);
            let length = whole.width().max(whole.height()) as usize;
            if !whole.common(&near).is_empty() {
                for (i, (x, y)) in raster::line(pair[0], pair[1]).into_iter().enumerate() {
                    let is_white = ((far + i) / (4 * thick as usize)).is_multiple_of(2);
                    let shade = if is_white { 255 } else { 0 };
                    // It is inside, where the picture is.
                    let dot = Area::sized(x, y, thick, thick);
                    let dot = dot.common(&dirty);
                    for y in dot.top..dot.bottom {
                        for x in dot.left..dot.right {
                            let at = start(x, y);
                            pixels[at..at + 4].copy_from_slice(&[shade, shade, shade, 255]);
                        }
                    }
                }
            }
            far += length;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pixels::{BLACK, CLEAR, WHITE};

    fn lens(zoom: f64, scale: f64) -> Lens {
        Lens {
            zoom,
            scale,
            space: (300.0, 200.0),
            scroll: (0.0, 0.0),
            margin: (MARGIN, MARGIN),
        }
    }

    /// Red of all pixels
    fn drawn(image: &Image, lens: Lens, look: &Look) -> (Area, Vec<u8>) {
        let whole = lens.whole(image);
        let mut pixels = vec![7; whole.count() * 4];
        draw(&mut pixels, whole, whole, image, &lens, look);
        (whole, pixels.chunks(4).map(|p| p[2]).collect())
    }

    #[test]
    fn sizes() {
        let mut image = Image::new(2, 1, WHITE);
        image.pixels[1] = BLACK;
        let (whole, pixels) = drawn(&image, lens(2.0, 1.0), &Look::default());
        assert_eq!(whole, Area::new(0, 0, 4, 2));
        assert_eq!(pixels, [255, 255, 0, 0, 255, 255, 0, 0]);
        // Smaller pictures have what is in the middle.
        let (whole, pixels) = drawn(&image, lens(0.5, 1.0), &Look::default());
        assert_eq!((whole, pixels), (Area::new(0, 0, 1, 1), vec![127]));
        let (_, pixels) = drawn(&Image::new(20, 1, CLEAR), lens(1.0, 1.0), &Look::default());
        assert_eq!((pixels[0], pixels[8], pixels[16]), (255, 214, 255));
    }

    #[test]
    fn grid_and_lines() {
        let image = Image::new(3, 3, WHITE);
        let look = Look {
            has_grid: true,
            lines: Vec::new(),
        };
        let (_, pixels) = drawn(&image, lens(8.0, 1.0), &look);
        assert_eq!((pixels[7], pixels[9]), (255, 255));
        assert!(pixels[8] < 220 && pixels[24 * 8 + 1] < 220);
        let look = Look {
            has_grid: true,
            lines: vec![Line::Around(Area::new(0, 0, 2, 3))],
        };
        // Too small for a grid
        let (_, pixels) = drawn(&image, lens(4.0, 1.0), &look);
        assert_eq!(pixels[1..7], [255, 255, 255, 0, 0, 0]);
        assert_eq!(pixels[8..12], [255; 4]);
        let line = Line::Through(vec![(0.0, 0.0), (1.0, 0.0), (0.0, 1.0)]);
        assert_eq!(line.points(2.0), [(0, 0), (2, 0), (0, 2), (0, 0)]);
        assert_eq!(line.area(2.0, 1), Area::new(-1, -1, 4, 4));
    }

    #[test]
    fn looking() {
        let mut lens = lens(4.0, 2.0);
        assert_eq!(lens.point((MARGIN + 8.0, MARGIN)), (2.0, 0.0));
        assert_eq!(lens.place((2.0, 0.0)), (MARGIN + 8.0, MARGIN));
        assert_eq!((lens.next(true), lens.next(false)), (6.0, 3.0));
        lens.zoom = 32.0;
        assert_eq!(lens.next(true), 32.0);
        lens.zoom = 1.0;
        lens.scroll = (100.0, 0.0);
        // The point at 50, 0 stays where it is.
        assert_eq!(lens.scroll_for(2.0, Some((50.0, 0.0))), (150.0, 0.0));
        assert_eq!(lens.fit((100, 100)), 1.0);
        assert_eq!(lens.fit((504, 100)), 0.5);
        assert_eq!(lens.fit((1, 1_000_000)), 0.125);
        lens.center((100, 400));
        assert_eq!(lens.margin, (100.0, MARGIN));
    }

    #[test]
    fn frames() {
        let mut screen = Screen::default();
        let mut lens = lens(1.0, 1.0);
        let now = Instant::now();
        let image = Image::new(2000, 100, WHITE);
        let update = |screen: &mut Screen, lens: &Lens, changed: Area, now: Instant| {
            screen
                .update(now, lens, &image, changed, Look::default())
                .unwrap()
        };
        let news = update(&mut screen, &lens, Area::default(), now);
        let Some(News::Memory(props, rect)) = news else {
            panic!("{news:?}");
        };
        assert!(props.contains(&val("width", "468")) && props.contains(&val("frame", "1")));
        assert_eq!(rect, [MARGIN, MARGIN, 468.0, 100.0]);
        assert_eq!(update(&mut screen, &lens, Area::default(), now), None);
        // Nothing is drawn while the compositor may still read.
        let changed = Area::new(10, 10, 20, 20);
        assert_eq!(update(&mut screen, &lens, changed, now), None);
        assert!(!screen.dirty.is_empty());
        screen.release(1);
        let news = update(&mut screen, &lens, Area::default(), now);
        let props = vec![val("frame", "2"), val("damage", "9 9 12 12")];
        assert_eq!(news, Some(News::Frame(props)));
        // What can't be seen doesn't matter.
        screen.release(2);
        let far = Area::new(900, 0, 901, 1);
        assert_eq!(update(&mut screen, &lens, far, now), None);
        // A bit further, there still is something.
        lens.scroll.0 = 150.0;
        assert_eq!(update(&mut screen, &lens, Area::default(), now), None);
        lens.scroll.0 = 600.0;
        let news = update(&mut screen, &lens, Area::default(), now);
        assert!(matches!(news, Some(News::Memory(_, [left, ..])) if left == 408.0));
        assert_eq!(screen.old.len(), 1);
        // Nobody says anything any more, such as after a crash.
        let later = now + Duration::from_secs(5);
        let news = update(&mut screen, &lens, Area::new(700, 0, 701, 1), later);
        assert!(matches!(news, Some(News::Frame(_))));
        screen.release(3);
        assert!(screen.old.is_empty());
    }
}
