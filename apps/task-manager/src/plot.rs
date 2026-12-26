//! Graphs of the last minute, as pictures with a line.
//!
//! They are drawn here and sent as PNG, which is small for something with so few colors. The colors are
//! ones that can be seen on dark and light, so nothing has to be drawn again if that changes.

use std::collections::HashMap;
use std::io::{self, Write};
use std::sync::{Arc, Mutex};

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use byo::Prop;
use byo::emitter::Emitter;
use byo_kit::out::val;
use byo_kit::page::Page;
use tiny_skia::{
    FillRule, LineCap, LineJoin, Paint, Path, PathBuilder, Pixmap, Rect, Stroke, StrokeDash,
    Transform,
};

use crate::history::History;

/// How many values a graph has. Between them is a minute.
pub const POINTS: usize = 61;

/// No picture is wider or higher than this.
const MOST: f64 = 1800.0;

/// How much base64 goes into one sequence
const PART: usize = 64 * 1024;

const GRID: Color = [128, 128, 128];

pub type Color = [u8; 3];

/// How large the view for a picture is, and how many pixels of the screen one of it is
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Size {
    pub width: f64,
    pub height: f64,
    pub scale: f64,
}

/// What is in one graph: the first line has a light color below it, the others are dashed.
pub struct Graph<'a> {
    pub lines: Vec<&'a History>,
    /// What is at the top
    pub top: f64,
}

fn paint(color: Color, alpha: u8) -> Paint<'static> {
    let mut paint = Paint::default();
    paint.set_color_rgba8(color[0], color[1], color[2], alpha);
    paint
}

/// The part of a picture that a graph is in
#[derive(Clone, Copy)]
struct Area {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    /// How wide a line is
    line: f32,
}

impl Area {
    /// Pieces of the line, between moments that nobody has measured
    fn pieces(&self, history: &History, top: f64) -> Vec<Vec<(f32, f32)>> {
        let values = history.tail(POINTS);
        let step = self.width / (values.len().max(2) - 1) as f32;
        // All of the line can be seen, also at the top and the bottom.
        let height = self.height - self.line;
        let mut pieces = vec![Vec::new()];
        for (i, (_, value)) in values.into_iter().enumerate() {
            let Some(value) = value else {
                pieces.push(Vec::new());
                continue;
            };
            let share = (value / top).clamp(0.0, 1.0) as f32;
            let y = self.y + self.line / 2.0 + height * (1.0 - share);
            if let Some(last) = pieces.last_mut() {
                last.push((self.x + step * i as f32, y));
            }
        }
        // A single one is no line.
        pieces.retain(|p| p.len() > 1);
        pieces
    }

    fn rectangle(&self, x: f32, y: f32, width: f32, height: f32) -> Option<Rect> {
        Rect::from_xywh(self.x + x, self.y + y, width, height)
    }

    /// Fine lines. Those that go up move along with time.
    fn draw_grid(&self, end: u64, pixmap: &mut Pixmap) {
        const ROWS: usize = 10;
        const SECONDS: u64 = 3;
        let paint = paint(GRID, 56);
        let line = (self.line / 2.0).max(1.0).round();
        let mut fill = |rect: Option<Rect>| {
            if let Some(rect) = rect {
                pixmap.fill_rect(rect, &paint, Transform::identity(), None);
            }
        };
        for row in 1..ROWS {
            let y = (self.height * row as f32 / ROWS as f32).round();
            fill(self.rectangle(0.0, y, self.width, line));
        }
        let first = end.saturating_sub(POINTS as u64);
        for i in (0..POINTS as u64).filter(|i| (first + i).is_multiple_of(SECONDS)) {
            let x = (self.width * i as f32 / (POINTS - 1) as f32).round();
            if x > 0.0 && x < self.width {
                fill(self.rectangle(x, 0.0, line, self.height));
            }
        }
    }

    fn draw(&self, graph: &Graph, color: Color, pixmap: &mut Pixmap) {
        for (i, history) in graph.lines.iter().enumerate() {
            let mut stroke = Stroke {
                width: self.line,
                line_cap: LineCap::Round,
                line_join: LineJoin::Round,
                ..Stroke::default()
            };
            if i > 0 {
                stroke.dash = StrokeDash::new(vec![self.line * 3.0, self.line * 3.0], 0.0);
            }
            for piece in self.pieces(history, graph.top) {
                if i == 0
                    && let Some(path) = path_of(&piece, Some(self.y + self.height))
                {
                    let paint = paint(color, 44);
                    pixmap.fill_path(
                        &path,
                        &paint,
                        FillRule::Winding,
                        Transform::identity(),
                        None,
                    );
                }
                if let Some(path) = path_of(&piece, None) {
                    let paint = paint(color, 255);
                    pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
                }
            }
        }
    }
}

/// A line through the points. With `bottom`, it is what is between them and that.
fn path_of(points: &[(f32, f32)], bottom: Option<f32>) -> Option<Path> {
    let (first, last) = (points.first()?, points.last()?);
    let mut path = PathBuilder::new();
    path.move_to(first.0, first.1);
    for (x, y) in &points[1..] {
        path.line_to(*x, *y);
    }
    if let Some(bottom) = bottom {
        path.line_to(last.0, bottom);
        path.line_to(first.0, bottom);
        path.close();
    }
    path.finish()
}

fn canvas(size: Size) -> Option<(Pixmap, f32)> {
    let scale = size.scale.clamp(1.0, 2.0);
    let scale = scale.min(MOST / size.width.max(size.height).max(1.0));
    let to = |length: f64| (length * scale).round() as u32;
    // Nothing is there if it is too small.
    let pixmap = Pixmap::new(to(size.width), to(size.height))?;
    Some((pixmap, scale as f32))
}

fn png_of(pixmap: Pixmap) -> Option<Vec<u8>> {
    let mut data = Vec::new();
    let mut encoder = png::Encoder::new(&mut data, pixmap.width(), pixmap.height());
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::Fast);
    let mut writer = encoder.write_header().ok()?;
    writer.write_image_data(&pixmap.take_demultiplied()).ok()?;
    writer.finish().ok()?;
    Some(data)
}

/// One graph that fills everything. Small ones have no grid.
pub fn one(size: Size, graph: &Graph, color: Color, has_grid: bool) -> Option<Vec<u8>> {
    let (mut pixmap, scale) = canvas(size)?;
    let area = Area {
        x: 0.0,
        y: 0.0,
        width: pixmap.width() as f32,
        height: pixmap.height() as f32,
        line: (if has_grid { 1.5 } else { 1.25 }) * scale,
    };
    if has_grid && let Some(history) = graph.lines.first() {
        area.draw_grid(history.end(), &mut pixmap);
    }
    area.draw(graph, color, &mut pixmap);
    png_of(pixmap)
}

/// How many are next to each other, and below each other, so that each is a bit wider than high
fn cells(count: usize, width: f64, height: f64) -> (usize, usize) {
    let ratio = width / height.max(1.0) / 1.6;
    let columns = (count as f64 * ratio).sqrt().round() as usize;
    let columns = columns.clamp(1, count.max(1));
    (columns, count.div_ceil(columns))
}

/// A graph in percent for each, all in one picture
pub fn each(size: Size, all: &[History], color: Color) -> Option<Vec<u8>> {
    let (mut pixmap, scale) = canvas(size)?;
    let (columns, rows) = cells(all.len(), size.width, size.height);
    let gap = (if columns > 12 { 2.0 } else { 6.0 }) * scale;
    let width = (pixmap.width() as f32 + gap) / columns as f32 - gap;
    let height = (pixmap.height() as f32 + gap) / rows as f32 - gap;
    let frame = Stroke {
        width: scale,
        ..Stroke::default()
    };
    for (i, history) in all.iter().enumerate() {
        let area = Area {
            x: (i % columns) as f32 * (width + gap),
            y: (i / columns) as f32 * (height + gap),
            width,
            height,
            line: 1.25 * scale,
        };
        let graph = Graph {
            lines: vec![history],
            top: 100.0,
        };
        area.draw(&graph, color, &mut pixmap);
        let half = scale / 2.0;
        if let Some(rect) = area.rectangle(half, half, width - scale, height - scale) {
            let path = PathBuilder::from_rect(rect);
            let paint = paint(GRID, 110);
            pixmap.stroke_path(&path, &paint, &frame, Transform::identity(), None);
        }
    }
    png_of(pixmap)
}

/// Several write to the same place.
#[derive(Clone)]
pub struct Shared(Arc<Mutex<Box<dyn Write + Send>>>);

impl Shared {
    pub fn new(writer: impl Write + Send + 'static) -> Self {
        Self(Arc::new(Mutex::new(Box::new(writer))))
    }
}

impl Write for Shared {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.0.lock().expect("nobody panics with it").write(data)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.lock().expect("nobody panics with it").flush()
    }
}

struct Sent {
    id: u32,
    png: Vec<u8>,
}

/// The pictures that the compositor has for us
pub struct Pictures {
    writer: Shared,
    next: u32,
    /// By what they are for
    sent: HashMap<String, Sent>,
    /// Those that nothing shows any more, once the next commands are there
    old: Vec<u32>,
}

impl Pictures {
    pub fn new(writer: Shared) -> Self {
        Self {
            writer,
            next: 1,
            sent: HashMap::new(),
            old: Vec::new(),
        }
    }

    /// Whoever writes the commands sees it if nobody is there any more.
    fn write(&mut self, payload: &[u8]) {
        let _ = Emitter::new(&mut self.writer).kitty_gfx_frame(payload);
    }

    /// Have this picture for something. Returns what a view needs to show it.
    pub fn put(&mut self, place: &str, png: Vec<u8>) -> Prop {
        let show = |id: u32| val("background-image", format!("$img({id})"));
        if let Some(sent) = self.sent.get(place)
            && sent.png == png
        {
            return show(sent.id);
        }
        let id = self.next;
        self.next += 1;
        let data = BASE64.encode(&png);
        let count = data.len().div_ceil(PART);
        for (i, part) in data.as_bytes().chunks(PART).enumerate() {
            let more = u8::from(i + 1 < count);
            let mut payload = match i {
                0 => format!("a=t,i={id},f=100,q=1,m={more};"),
                _ => format!("m={more};"),
            }
            .into_bytes();
            payload.extend_from_slice(part);
            self.write(&payload);
        }
        let old = self.sent.insert(place.to_owned(), Sent { id, png });
        self.old.extend(old.map(|o| o.id));
        show(id)
    }

    /// Nothing is shown any more once the next commands are sent.
    pub fn clear(&mut self) {
        self.old.extend(self.sent.drain().map(|(_, sent)| sent.id));
    }

    /// The commands are sent, so the compositor can forget the old ones.
    pub fn sweep(&mut self) {
        for id in std::mem::take(&mut self.old) {
            self.write(format!("a=d,d=I,i={id},q=2").as_bytes());
        }
    }
}

/// Texts that change often. Only those that are different are sent.
#[derive(Debug, Default)]
pub struct Texts(HashMap<String, String>);

impl Texts {
    pub fn set(&mut self, id: &str, content: &str, page: &mut Page) {
        if self.0.get(id).is_some_and(|old| old == content) {
            return;
        }
        page.patch("text", id, &[val("content", content)]);
        self.0.insert(id.to_owned(), content.to_owned());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: Color = [200, 40, 40];
    const SIZE: Size = Size {
        width: 120.0,
        height: 50.0,
        scale: 2.0,
    };

    fn pixels(png: &[u8]) -> (u32, u32, Vec<u8>) {
        let mut reader = png::Decoder::new(io::Cursor::new(png)).read_info().unwrap();
        let mut data = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut data).unwrap();
        (info.width, info.height, data)
    }

    #[test]
    fn lines() {
        let mut history = History::new(POINTS);
        for _ in 0..30 {
            history.push(Some(50.0));
        }
        let graph = Graph {
            lines: vec![&history],
            top: 100.0,
        };
        let (width, height, data) = pixels(&one(SIZE, &graph, RED, false).unwrap());
        assert_eq!((width, height), (240, 100));
        let at = |x: usize, y: usize| &data[(y * 240 + x) * 4..][..4];
        assert_eq!(at(200, 50), [200, 40, 40, 255], "the line");
        assert_eq!(at(200, 90)[3], 44, "below it");
        assert_eq!(at(200, 10)[3], 0, "above it");
        assert_eq!(at(20, 90)[3], 0, "nobody has measured that");
        assert!(one(Size { width: 0.0, ..SIZE }, &graph, RED, true).is_none());
        // The grid moves.
        let before = one(SIZE, &graph, RED, true).unwrap();
        history.push(Some(50.0));
        let graph = Graph {
            lines: vec![&history],
            top: 100.0,
        };
        assert_ne!(before, one(SIZE, &graph, RED, true).unwrap());
    }

    #[test]
    fn many() {
        assert_eq!(cells(1, 600.0, 280.0), (1, 1));
        assert_eq!(cells(8, 600.0, 280.0), (3, 3));
        assert_eq!(cells(64, 600.0, 280.0), (9, 8));
        let all = vec![History::new(POINTS); 5];
        assert_eq!(pixels(&each(SIZE, &all, RED).unwrap()).0, 240);
    }

    #[test]
    fn only_new_pictures_are_sent() {
        #[derive(Clone, Default)]
        struct Buffer(Arc<Mutex<Vec<u8>>>);
        impl Write for Buffer {
            fn write(&mut self, data: &[u8]) -> io::Result<usize> {
                self.0.lock().unwrap().extend(data);
                Ok(data.len())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let buffer = Buffer::default();
        let take = || String::from_utf8(std::mem::take(&mut *buffer.0.lock().unwrap())).unwrap();
        let mut pictures = Pictures::new(Shared::new(buffer.clone()));
        let first = pictures.put("a", vec![1, 2, 3]);
        assert_eq!(take(), "\x1b_Ga=t,i=1,f=100,q=1,m=0;AQID\x1b\\");
        assert_eq!(pictures.put("a", vec![1, 2, 3]), first);
        pictures.sweep();
        assert_eq!(take(), "");
        assert_ne!(pictures.put("a", vec![4]), first);
        take();
        pictures.sweep();
        assert_eq!(take(), "\x1b_Ga=d,d=I,i=1,q=2\x1b\\");
    }
}
