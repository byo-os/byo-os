//! Draws the map in a thread of its own, into memory that the compositor shows, see `BUFFERS.md`.

use std::io;
use std::sync::Arc;

#[cfg(not(target_os = "wasi"))]
use byo::Prop;
#[cfg(not(target_os = "wasi"))]
use byo::memory::Shared;
use byo_kit::formats;
#[cfg(not(target_os = "wasi"))]
use byo_kit::out::val;
#[cfg(not(target_os = "wasi"))]
use memmap2::{MmapMut, MmapOptions};

use crate::kinds::{COUNT, Kind};
use crate::layout::{Look, Map, Rect, Wish};
use crate::paint::{self, Style};
use crate::scan::Scan;
use crate::tree::{ROOT, Sums, Tree};

/// Where there is space for a name, and for a size below it, in logical pixels
const NAME: (f32, f32) = (64.0, 24.0);
const SIZE: f32 = 42.0;
/// So many texts are enough.
const LABELS: usize = 90;
/// Graphics cards have no larger pictures.
const LARGEST: f32 = 8192.0;

pub struct Order {
    pub scan: Arc<Scan>,
    /// What the tree was for. The numbers of files mean something else after that.
    pub epoch: u64,
    pub wish: Wish,
    pub style: Style,
    /// Memory that nobody looks at any more
    pub spare: Option<Canvas>,
}

/// A name on the map, in logical pixels
#[derive(Debug, Clone, PartialEq)]
pub struct Label {
    pub rect: Rect,
    pub name: String,
    pub size: String,
    /// That of the file, or `None` for a frame
    pub kind: Option<Kind>,
}

pub struct Picture {
    pub epoch: u64,
    pub canvas: Canvas,
    pub map: Map,
    pub wish: Wish,
    pub labels: Vec<Label>,
    /// How much of each kind is in what is shown
    pub kinds: [Sums; COUNT],
}

/// Pixels that the compositor shows
pub struct Canvas {
    #[cfg(target_os = "wasi")]
    pixels: Vec<u8>,
    #[cfg(not(target_os = "wasi"))]
    memory: Shared,
    #[cfg(not(target_os = "wasi"))]
    pixels: MmapMut,
    width: usize,
    height: usize,
}

impl Canvas {
    #[cfg(target_os = "wasi")]
    fn new(width: usize, height: usize) -> io::Result<Self> {
        let length = width * height * 4;
        if length == 0 || length > 64 * 1024 * 1024 {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        Ok(Self {
            width,
            height,
            pixels: vec![0; length],
        })
    }
    #[cfg(target_os = "wasi")]
    pub fn picture(&self) -> byo_kit::icons::Picture {
        let mut rgba = self.pixels.clone();
        for pixel in rgba.chunks_exact_mut(4) {
            pixel.swap(0, 2);
        }
        byo_kit::icons::Picture {
            width: self.width as u32,
            height: self.height as u32,
            rgba,
        }
    }

    #[cfg(not(target_os = "wasi"))]
    fn new(width: usize, height: usize) -> io::Result<Self> {
        let length = width * height * 4;
        if length == 0 {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let memory = Shared::new(length as u64)?;
        // SAFETY: Nobody makes it smaller.
        let pixels = unsafe { MmapOptions::new().len(length).map_mut(memory.file())? };
        Ok(Self {
            memory,
            pixels,
            width,
            height,
        })
    }

    #[cfg(not(target_os = "wasi"))]
    pub fn props(&self, frame: u64) -> [Prop; 6] {
        [
            self.memory.prop(),
            val("width", self.width.to_string()),
            val("height", self.height.to_string()),
            val("stride", (self.width * 4).to_string()),
            val("format", "argb8888"),
            val("frame", frame.to_string()),
        ]
    }
}

/// How many pixels there are for a view of this size, and how many of them a logical one is
pub fn fit(width: f64, height: f64, scale: f64) -> (f32, f32, f32) {
    let scale = scale.max(1.0) as f32;
    let (width, height) = (width.max(0.0) as f32, height.max(0.0) as f32);
    let scale = scale.min(LARGEST / width.max(height).max(1.0));
    ((width * scale).round(), (height * scale).round(), scale)
}

fn labels(tree: &Tree, map: &Map, wish: &Wish) -> Vec<Label> {
    let is_file = |look| matches!(look, Look::File);
    let mut all: Vec<(f32, Label)> = Vec::new();
    for tile in &map.tiles {
        if !matches!(tile.look, Look::File | Look::Frame) {
            continue;
        }
        let rect = tile.rect.unscaled(wish.scale);
        if rect.width() < NAME.0 || rect.height() < NAME.1 {
            continue;
        }
        let size = tree.size(tile.node, wish.measure);
        let has_size = !is_file(tile.look) || rect.height() >= SIZE;
        // Frames come first, as they say what everything in them is.
        let weight = match is_file(tile.look) {
            true => rect.width() * rect.height(),
            false => f32::MAX,
        };
        all.push((
            weight,
            Label {
                rect,
                name: tree.title(tile.node),
                size: if has_size {
                    formats::bytes(size)
                } else {
                    String::new()
                },
                kind: is_file(tile.look).then_some(tile.kind),
            },
        ));
    }
    all.sort_by(|a, b| b.0.total_cmp(&a.0));
    all.truncate(LABELS);
    all.into_iter().map(|(_, label)| label).collect()
}

pub fn draw(order: Order) -> io::Result<Picture> {
    let Order {
        scan,
        epoch,
        mut wish,
        style,
        spare,
    } = order;
    let (map, labels, kinds) = {
        let state = scan.lock();
        // It could have been taken out since.
        if !state.tree.is_there(wish.folder) {
            wish.folder = ROOT;
        }
        let map = Map::new(&state.tree, wish);
        let labels = labels(&state.tree, &map, &wish);
        (map, labels, state.tree.kinds(wish.folder))
    };
    let (width, height) = (wish.width as usize, wish.height as usize);
    let spare = spare.filter(|c| (c.width, c.height) == (width, height));
    let mut canvas = match spare {
        Some(canvas) => canvas,
        None => Canvas::new(width, height)?,
    };
    paint::paint(&map, style, (width, height), &mut canvas.pixels);
    Ok(Picture {
        epoch,
        canvas,
        map,
        wish,
        labels,
        kinds,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scan::tests::{Folder, wait};
    use crate::tree::Measure;

    #[test]
    fn sizes() {
        assert_eq!(fit(100.0, 50.5, 2.0), (200.0, 101.0, 2.0));
        assert_eq!(fit(8192.0, 100.0, 2.0), (8192.0, 100.0, 1.0));
        assert_eq!(fit(-1.0, 0.0, 0.0), (0.0, 0.0, 1.0));
    }

    #[test]
    fn a_picture() {
        let folder = Folder::new("picture");
        folder.write("in/film.mp4", 30_000);
        folder.write("song.mp3", 10_000);
        let scan = Scan::start(folder.0.clone(), false);
        wait(&scan);
        let (width, height, scale) = fit(400.0, 300.0, 2.0);
        let order = |spare| Order {
            scan: scan.clone(),
            epoch: 7,
            wish: Wish {
                folder: 12345,
                width,
                height,
                scale,
                measure: Measure::Length,
            },
            style: Style::default(),
            spare,
        };
        let picture = draw(order(None)).unwrap();
        assert_eq!((picture.wish.folder, picture.epoch), (ROOT, 7));
        assert_eq!(picture.canvas.pixels.len(), 800 * 600 * 4);
        let names: Vec<_> = picture
            .labels
            .iter()
            .map(|l| (&*l.name, &*l.size))
            .collect();
        let expected = [
            ("in", "30.0 KB"),
            ("film.mp4", "30.0 KB"),
            ("song.mp3", "10.0 KB"),
        ];
        assert_eq!(names, expected);
        assert!(picture.labels[0].kind.is_none() && picture.labels[0].rect.width() <= 400.0);
        assert!(picture.canvas.props(3).contains(&val("frame", "3")));
        // The same memory once more
        let place = picture.canvas.pixels.as_ptr();
        let again = draw(order(Some(picture.canvas))).unwrap();
        assert_eq!(again.canvas.pixels.as_ptr(), place);
    }
}
