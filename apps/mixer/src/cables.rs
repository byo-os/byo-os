//! Draws the cables into memory that the compositor shows, see `BUFFERS.md`.

use std::io;

use byo::Prop;
use byo::memory::Shared;
use byo_kit::out::val;
use memmap2::{MmapMut, MmapOptions};
use tiny_skia::{Color, LineCap, Paint, PathBuilder, PixmapMut, Stroke, Transform};

use crate::board::Point;

pub type Rgb = [u8; 3];

/// One for each source. All can be seen on dark and light.
pub const COLORS: [Rgb; 8] = [
    [52, 132, 228],
    [230, 126, 34],
    [46, 160, 90],
    [200, 70, 160],
    [130, 100, 220],
    [200, 160, 20],
    [30, 165, 175],
    [215, 75, 70],
];

/// How wide cables are, in logical pixels
const WIDE: f64 = 3.5;
/// No picture is wider or higher than this.
const LARGEST: f64 = 8192.0;
/// So many pictures can be on their way to the screen.
const MOST: usize = 4;

#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub curve: [Point; 4],
    pub color: Rgb,
    /// Someone has clicked on it.
    pub is_picked: bool,
}

/// How large the view is, in logical pixels, and how many real ones each of them is
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Size {
    pub width: f64,
    pub height: f64,
    pub scale: f64,
}

impl Size {
    fn pixels(&self) -> (u32, u32, f64) {
        let scale = self.scale.max(1.0);
        let scale = scale.min(LARGEST / self.width.max(self.height).max(1.0));
        let to = |length: f64| (length.max(0.0) * scale).round() as u32;
        (to(self.width), to(self.height), scale)
    }
}

struct Canvas {
    memory: Shared,
    pixels: MmapMut,
    size: (u32, u32),
    /// The picture in it
    frame: u64,
}

impl Canvas {
    fn new(size: (u32, u32)) -> io::Result<Self> {
        let length = size.0 as usize * size.1 as usize * 4;
        if length == 0 {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let memory = Shared::new(length as u64)?;
        // SAFETY: Nobody makes it smaller.
        let pixels = unsafe { MmapOptions::new().len(length).map_mut(memory.file())? };
        Ok(Self {
            memory,
            pixels,
            size,
            frame: 0,
        })
    }

    fn props(&self) -> [Prop; 6] {
        [
            self.memory.prop(),
            val("width", self.size.0.to_string()),
            val("height", self.size.1.to_string()),
            val("stride", (self.size.0 * 4).to_string()),
            val("format", "abgr8888"),
            val("frame", self.frame.to_string()),
        ]
    }
}

/// The pieces of memory that pictures are in
#[derive(Default)]
pub struct Pool {
    all: Vec<Canvas>,
    /// The compositor can still be reading these.
    left: Vec<Canvas>,
    frame: u64,
    released: u64,
}

impl Pool {
    /// Returns the props of the `buffer`. `None` if there is no memory that nobody reads, so it has to be tried again
    /// after the next `.release`.
    pub fn draw(&mut self, size: Size, lines: &[Line]) -> io::Result<Option<[Prop; 6]>> {
        let (width, height, scale) = size.pixels();
        let (last, released) = (self.frame, self.released);
        // The last one is still shown.
        let is_free = |c: &Canvas| c.frame != last && c.frame <= released;
        self.all
            .retain(|c| !is_free(c) || c.size == (width, height));
        let mut canvas = match self.all.iter().position(is_free) {
            Some(at) => self.all.remove(at),
            None if self.all.len() >= MOST => return Ok(None),
            None => Canvas::new((width, height))?,
        };
        paint(&mut canvas.pixels, (width, height), scale, lines);
        self.frame += 1;
        canvas.frame = self.frame;
        let props = canvas.props();
        self.all.push(canvas);
        Ok(Some(props))
    }

    /// The compositor has read all pictures up to this one.
    pub fn release(&mut self, frame: u64) {
        self.released = self.released.max(frame);
    }

    /// Nobody shows the `buffer` any more.
    pub fn leave(&mut self) {
        let all = std::mem::take(&mut self.all);
        drop(std::mem::replace(&mut self.left, all));
    }
}

fn paint(pixels: &mut [u8], (width, height): (u32, u32), scale: f64, lines: &[Line]) {
    let Some(mut pixmap) = PixmapMut::from_bytes(pixels, width, height) else {
        return;
    };
    pixmap.fill(Color::TRANSPARENT);
    let to = |(x, y): Point| ((x * scale) as f32, (y * scale) as f32);
    for line in lines {
        let [a, b, c, d] = line.curve.map(to);
        let mut path = PathBuilder::new();
        path.move_to(a.0, a.1);
        path.cubic_to(b.0, b.1, c.0, c.1, d.0, d.1);
        let Some(path) = path.finish() else {
            continue;
        };
        let mut stroke = |wide: f64, alpha: u8| {
            let mut paint = Paint::default();
            let [r, g, b] = line.color;
            paint.set_color_rgba8(r, g, b, alpha);
            let stroke = Stroke {
                width: (wide * scale) as f32,
                line_cap: LineCap::Round,
                ..Stroke::default()
            };
            pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
        };
        if line.is_picked {
            stroke(WIDE * 3.0, 90);
        }
        stroke(WIDE, 255);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cable() {
        let line = |is_picked| Line {
            curve: [(0.0, 10.0), (10.0, 10.0), (30.0, 10.0), (40.0, 10.0)],
            color: [200, 100, 50],
            is_picked,
        };
        let mut pixels = vec![9; 80 * 40 * 4];
        paint(&mut pixels, (80, 40), 2.0, &[line(false)]);
        let at = |pixels: &[u8], x: usize, y: usize| {
            let start = (y * 80 + x) * 4;
            [
                pixels[start],
                pixels[start + 1],
                pixels[start + 2],
                pixels[start + 3],
            ]
        };
        assert_eq!(at(&pixels, 40, 20), [200, 100, 50, 255]);
        assert_eq!(at(&pixels, 40, 28), [0; 4]);
        paint(&mut pixels, (80, 40), 2.0, &[line(true)]);
        // It is faint around it then.
        let [.., alpha] = at(&pixels, 40, 28);
        assert!(alpha > 0 && alpha < 255, "{alpha}");
    }

    #[test]
    fn memory_is_used_again() {
        let size = Size {
            width: 8.0,
            height: 4.0,
            scale: 2.0,
        };
        let mut pool = Pool::default();
        for _ in 0..MOST {
            assert!(pool.draw(size, &[]).unwrap().is_some());
        }
        assert!(pool.draw(size, &[]).unwrap().is_none());
        // The last one is still shown.
        pool.release(MOST as u64);
        assert!(pool.draw(size, &[]).unwrap().is_some());
        assert_eq!(pool.all.len(), MOST);
        // Those of another size aren't kept.
        pool.release(MOST as u64 + 1);
        let props = pool
            .draw(Size { width: 9.0, ..size }, &[])
            .unwrap()
            .unwrap();
        assert!(props.contains(&val("width", "18")));
        assert_eq!(pool.all.len(), 2);
        assert!(pool.draw(Size::default(), &[]).is_err());
    }
}
