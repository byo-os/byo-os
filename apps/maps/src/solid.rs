//! Draws houses with walls, as if one looked down on the middle of the map.
//!
//! What is higher moves away from the middle, and covers what is below it. How high something is is kept for each
//! point of the picture, and the highest wins. So nothing has to be sorted, which couldn't be right for courtyards and
//! houses around others anyway. It also doesn't matter that houses at the edge of a tile are in both.

use std::ops::Range;
use std::sync::{Arc, Mutex};

use crate::geo::Camera;
use crate::mvt::EXTENT;
use crate::shapes::{House, Shapes};
use crate::style::{Ink, SHADOWS, Theme};
use crate::tiles::Tile;

type At = (f64, f64);

/// Houses begin to grow out of the ground here, and are as high as they should be at the second one.
pub const FROM: f64 = 15.5;
const GROWN: f64 = 16.0;
/// How much is drawn around the window, so that it is there already while the map moves
pub const MARGIN: f64 = 64.0;
/// How far above the ground one looks from, compared to how far the corners of the window are from each other
const EYE: f64 = 1.1;
/// How far roofs are moved for each bit that they are high, if all are moved the same way
const SLANT: f32 = 0.4;
/// The same for shadows, to the right and to the bottom
const SHADOW: f32 = 0.3;
/// A shadow is drawn in squares of so many pixels, and blurred.
const CELL: f64 = 2.0;
/// How wide the edge of a roof is, in pixels. Those of houses that are smaller than the second one would only be a blot.
const LINE: f64 = 0.8;
const SMALL: f64 = 5.0;
/// So many rows of the picture are drawn at a time.
const ROWS: usize = 32;
const THREADS: usize = 4;
/// Edges are a bit above their roof.
const ABOVE: f32 = 1e-4;
/// What is further to the side than this isn't there.
const THIN: f32 = 0.05;

/// All that a picture depends on, besides the houses
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Scene {
    pub camera: Camera,
    /// How large the window is, and what one looks down on
    pub size: At,
    pub middle: At,
    /// How many pixels of the screen one is
    pub scale: f64,
    pub theme: Theme,
    /// All roofs are moved the same way, so that nothing moves by itself when the map does.
    pub is_slanted: bool,
}

/// How exact a picture is
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Quality {
    /// How many pixels of the screen one of the picture is
    pub divider: u32,
    /// How many points of each are looked at, in both directions
    pub samples: u32,
}

impl Quality {
    /// For when nothing moves
    pub fn best(scale: f64) -> Self {
        Self {
            divider: 1,
            samples: if scale < 1.5 { 4 } else { 2 },
        }
    }

    pub fn quick(divider: u32) -> Self {
        Self {
            divider,
            samples: 2,
        }
    }
}

impl Scene {
    /// How large the picture is in its own pixels
    pub fn pixels(&self, quality: Quality) -> (usize, usize) {
        let along = |size: f64| {
            ((size + 2.0 * MARGIN) * self.density(quality))
                .ceil()
                .max(1.0)
        };
        (along(self.size.0) as usize, along(self.size.1) as usize)
    }

    /// How large it is on the map
    pub fn extent(&self, quality: Quality) -> At {
        let (width, height) = self.pixels(quality);
        let density = self.density(quality);
        (width as f64 / density, height as f64 / density)
    }

    fn density(&self, quality: Quality) -> f64 {
        self.scale / f64::from(quality.divider)
    }

    /// How much of their height houses have already
    fn growth(&self) -> f64 {
        let share = (self.camera.zoom - FROM) / (GROWN - FROM);
        let share = share.clamp(0.0, 1.0);
        share * share * (3.0 - 2.0 * share)
    }

    fn eye(&self) -> f64 {
        (self.size.0.hypot(self.size.1) * EYE).max(1.0)
    }
}

/// Where something is in the picture. Points are counted from the middle, in samples.
struct Projection {
    middle: [f32; 2],
    eye: f32,
    /// How high something of one meter is, as a share of the way to the eye
    meter: f32,
    slant: Option<[f32; 2]>,
}

impl Projection {
    fn new(scene: &Scene, density: f64) -> Self {
        let eye = scene.eye();
        let along = |middle: f64| ((middle + MARGIN) * density) as f32;
        Self {
            middle: [along(scene.middle.0), along(scene.middle.1)],
            eye: (eye * density) as f32,
            meter: (scene.growth() / scene.camera.meters() / eye) as f32,
            slant: scene
                .is_slanted
                .then_some([0.0, -SLANT * (eye * density) as f32]),
        }
    }

    /// How far something of that height is moved. It grows more slowly the higher it is, so not even a tower
    /// comes too close.
    fn lift(&self, meters: f32) -> f32 {
        let share = meters * self.meter;
        share / (1.0 + share)
    }

    fn at(&self, [x, y]: [f32; 2], lift: f32) -> [f32; 2] {
        let [left, top] = self.middle;
        match self.slant {
            Some([right, down]) => [left + x + right * lift, top + y + down * lift],
            None => [left + x * (1.0 + lift), top + y * (1.0 + lift)],
        }
    }

    /// How high the points of a wall are that is at `at` and faces `[u, v]`. Nothing if one can't see that side.
    fn wall(&self, [x, y]: [f32; 2], [u, v]: [f32; 2], lifts: [f32; 2]) -> Option<Plane> {
        let away = u * x + v * y;
        let (by, start) = match self.slant {
            Some([right, down]) => {
                let by = u * right + v * down;
                (by, 1.0 - away / by)
            }
            None => (away, 0.0),
        };
        if by * (lifts[1] - lifts[0]) > -THIN {
            return None;
        }
        let (right, down) = (u / by, v / by);
        let start = start - right * self.middle[0] - down * self.middle[1];
        Some(Plane { right, down, start })
    }
}

/// How high the points of a face are: 1 on the ground, and more above it. It is 0 where there is nothing.
#[derive(Clone, Copy)]
struct Plane {
    right: f32,
    down: f32,
    start: f32,
}

impl Plane {
    fn flat(start: f32) -> Self {
        Self {
            right: 0.0,
            down: 0.0,
            start,
        }
    }
}

#[derive(Clone, Copy)]
struct Edge {
    top: f32,
    bottom: f32,
    /// Where it is at the top, and how far it goes to the right with each row
    x: f32,
    slope: f32,
}

struct Face {
    edges: Range<usize>,
    top: f32,
    bottom: f32,
    plane: Plane,
    color: u32,
}

impl Face {
    /// Those of some rows that it is in
    fn rows(&self, rows: &Range<usize>) -> Range<usize> {
        let row = |y: f32| (y - 0.5).ceil().max(0.0) as usize;
        row(self.top).max(rows.start)..row(self.bottom).min(rows.end)
    }
}

/// Everything that is drawn, in any order
#[derive(Default)]
struct Faces {
    edges: Vec<Edge>,
    faces: Vec<Face>,
}

impl Faces {
    fn edge(&mut self, from: [f32; 2], to: [f32; 2]) {
        let (from, to) = if from[1] <= to[1] {
            (from, to)
        } else {
            (to, from)
        };
        // It is in no row.
        if from[1] == to[1] {
            return;
        }
        self.edges.push(Edge {
            top: from[1],
            bottom: to[1],
            x: from[0],
            slope: (to[0] - from[0]) / (to[1] - from[1]),
        });
    }

    /// All edges from this one on are a face.
    fn close(&mut self, first: usize, plane: Plane, color: u32) {
        let edges = &self.edges[first..];
        if edges.is_empty() {
            return;
        }
        let top = edges.iter().map(|e| e.top).fold(f32::MAX, f32::min);
        let bottom = edges.iter().map(|e| e.bottom).fold(f32::MIN, f32::max);
        self.faces.push(Face {
            edges: first..self.edges.len(),
            top,
            bottom,
            plane,
            color,
        });
    }

    fn quad(&mut self, corners: [[f32; 2]; 4], plane: Plane, color: u32) {
        let first = self.edges.len();
        for (i, corner) in corners.iter().enumerate() {
            self.edge(*corner, corners[(i + 1) % 4]);
        }
        self.close(first, plane, color);
    }
}

/// Call something with each run of samples that is inside of edges, in some rows.
fn fill(
    edges: &[Edge],
    rows: Range<usize>,
    width: usize,
    crossed: &mut Vec<f32>,
    mut run: impl FnMut(usize, Range<usize>),
) {
    for row in rows {
        let y = row as f32 + 0.5;
        let here = edges.iter().filter(|e| e.top <= y && y < e.bottom);
        crossed.clear();
        crossed.extend(here.map(|e| e.x + (y - e.top) * e.slope));
        crossed.sort_unstable_by(f32::total_cmp);
        for pair in crossed.chunks_exact(2) {
            let column = |x: f32| (x - 0.5).ceil().clamp(0.0, width as f32) as usize;
            let (from, to) = (column(pair[0]), column(pair[1]));
            if from < to {
                run(row, from..to);
            }
        }
    }
}

fn solid([r, g, b]: [u8; 3]) -> u32 {
    u32::from_be_bytes([255, r, g, b])
}

/// Whether this isn't really where a house ends, but where the data of a tile does
fn is_cut(from: [i16; 2], to: [i16; 2]) -> bool {
    let is_outside = |at: i16| !(0.0..=EXTENT).contains(&f64::from(at));
    (0..2).any(|i| from[i] == to[i] && is_outside(from[i]))
}

/// The shadow on the ground. Its squares stay where they are on the map while that moves, or its edges would tremble.
struct Shade {
    /// Where its first square starts in the picture, in pixels of the map
    start: [f64; 2],
    width: usize,
    height: usize,
    faces: Faces,
}

impl Shade {
    fn new(scene: &Scene) -> Self {
        let Scene { camera, size, .. } = scene;
        let world = camera.scale();
        let start =
            |place: f64, size: f64| (size / 2.0 + MARGIN - place * world).rem_euclid(CELL) - CELL;
        let count = |size: f64| ((size + 2.0 * MARGIN) / CELL).ceil() as usize + 3;
        Self {
            start: [start(camera.x, size.0), start(camera.y, size.1)],
            width: count(size.0),
            height: count(size.1),
            faces: Faces::default(),
        }
    }

    /// How dark each square is, from 0 to 1
    fn squares(&self) -> Vec<f32> {
        let (width, height) = (self.width, self.height);
        let mut squares = vec![0.0; width * height];
        let mut crossed = Vec::new();
        for face in &self.faces.faces {
            let edges = &self.faces.edges[face.edges.clone()];
            let rows = face.rows(&(0..height));
            fill(edges, rows, width, &mut crossed, |row, columns| {
                squares[row * width..][columns].fill(1.0);
            });
        }
        let mut blurred = squares.clone();
        for _ in 0..2 {
            let rows = squares.chunks_exact(width);
            for (from, to) in rows.zip(blurred.chunks_exact_mut(width)) {
                for (x, to) in to.iter_mut().enumerate() {
                    let sides = from[x.saturating_sub(1)] + from[(x + 1).min(width - 1)];
                    *to = (sides + from[x]) / 3.0;
                }
            }
            for (y, to) in squares.chunks_exact_mut(width).enumerate() {
                let row = |y: usize| &blurred[y * width..][..width];
                let (above, own) = (row(y.saturating_sub(1)), row(y));
                let below = row((y + 1).min(height - 1));
                for (x, to) in to.iter_mut().enumerate() {
                    *to = (above[x] + own[x] + below[x]) / 3.0;
                }
            }
        }
        squares
    }
}

/// How dark the shadow is at each pixel of a picture
struct Shadow<'a> {
    squares: &'a [f32],
    width: usize,
    height: usize,
    start: [f64; 2],
    density: f64,
}

impl Shadow<'_> {
    /// The square that is before a pixel, and how far it is to the next one
    fn between(&self, pixel: usize, start: f64, count: usize) -> (usize, f32) {
        let at = ((pixel as f64 + 0.5) / self.density - start) / CELL - 0.5;
        let at = at.clamp(0.0, (count - 2) as f64);
        (at as usize, at.fract() as f32)
    }

    fn row(&self, y: usize) -> impl Fn(usize) -> f32 {
        let (row, down) = self.between(y, self.start[1], self.height);
        let above = &self.squares[row * self.width..][..self.width];
        let below = &self.squares[(row + 1) * self.width..][..self.width];
        move |x| {
            let (column, right) = self.between(x, self.start[0], self.width);
            let along = |row: &[f32]| row[column] + (row[column + 1] - row[column]) * right;
            along(above) + (along(below) - along(above)) * down
        }
    }
}

/// Puts houses into faces.
struct Builder {
    projection: Projection,
    /// How large the picture is, in samples
    size: [f32; 2],
    /// From samples to squares of the shadow, counted from the middle
    squares: f32,
    middle: [f32; 2],
    line: f32,
    small: f32,
    roof: u32,
    edge: u32,
    theme: Theme,
    faces: Faces,
    shade: Shade,
}

impl Builder {
    fn new(scene: &Scene, density: f64, size: [usize; 2]) -> Self {
        let shade = Shade::new(scene);
        let square = |middle: f64, start: f64| ((middle + MARGIN - start) / CELL) as f32;
        Self {
            projection: Projection::new(scene, density),
            size: size.map(|s| s as f32),
            squares: (1.0 / density / CELL) as f32,
            middle: [
                square(scene.middle.0, shade.start[0]),
                square(scene.middle.1, shade.start[1]),
            ],
            // Thinner ones would have holes.
            line: (LINE * density).max(1.0) as f32,
            small: (SMALL * density) as f32,
            roof: solid(scene.theme.color(Ink::House)),
            edge: solid(scene.theme.color(Ink::HouseEdge)),
            theme: scene.theme,
            faces: Faces::default(),
            shade,
        }
    }

    /// Whether any of it can be seen, or its shadow. The corners are counted from the middle.
    fn is_near(&self, from: [f32; 2], to: [f32; 2], lift: f32) -> bool {
        let corners = [
            self.projection.at(from, 0.0),
            self.projection.at(to, 0.0),
            self.projection.at(from, lift),
            self.projection.at(to, lift),
        ];
        let shadow = lift * SHADOW * self.projection.eye + self.line;
        (0..2).all(|i| {
            let least = corners.iter().map(|c| c[i]).fold(f32::MAX, f32::min);
            let most = corners.iter().map(|c| c[i]).fold(f32::MIN, f32::max);
            least < self.size[i] && most + shadow > 0.0
        })
    }

    /// Where the shadow of a point is that is this high
    fn shadow(&self, [x, y]: [f32; 2], lift: f32) -> [f32; 2] {
        let by = lift * SHADOW * self.projection.eye;
        [
            self.middle[0] + (x + by) * self.squares,
            self.middle[1] + (y + by) * self.squares,
        ]
    }

    /// `place` says where a point of the tile is, from the middle.
    fn add(&mut self, house: &House, place: impl Fn([i16; 2]) -> [f32; 2]) {
        let lifts = [house.base.min(house.top), house.top].map(|m| self.projection.lift(m));
        let [left, top, right, bottom] = house.piece.bounds;
        let (from, to) = (place([left, top]), place([right, bottom]));
        if !self.is_near(from, to, lifts[1]) {
            return;
        }
        let has_lines = (to[0] - from[0]).max(to[1] - from[1]) > self.small;
        let (roof, shadow) = (self.faces.edges.len(), self.shade.faces.edges.len());
        for ring in house.piece.shape.parts() {
            for (a, b) in around(ring) {
                let [a, b] = [a, b].map(&place);
                let ends = [a, b].map(|p| self.projection.at(p, lifts[1]));
                self.faces.edge(ends[0], ends[1]);
                let ends = [a, b].map(|p| self.shadow(p, lifts[0]));
                self.shade.faces.edge(ends[0], ends[1]);
            }
        }
        self.faces
            .close(roof, Plane::flat(1.0 + lifts[1]), self.roof);
        self.shade.faces.close(shadow, Plane::flat(0.0), 0);
        for ring in house.piece.shape.parts() {
            for (a, b) in around(ring).filter(|(a, b)| !is_cut(*a, *b)) {
                self.add_side([a, b].map(&place), lifts, has_lines);
            }
        }
    }

    /// A wall, its shadow, and the edge of the roof above it. The house is to the right of it.
    fn add_side(&mut self, [a, b]: [[f32; 2]; 2], lifts: [f32; 2], has_line: bool) {
        let [x, y] = [b[0] - a[0], b[1] - a[1]];
        let length = x.hypot(y);
        if length == 0.0 {
            return;
        }
        // Where it faces
        let [u, v] = [y / length, -x / length];
        if has_line {
            let [a, b] = [a, b].map(|p| self.projection.at(p, lifts[1]));
            let [right, down] = [u, v].map(|n| n * self.line / 2.0);
            let corners = [
                [a[0] + right, a[1] + down],
                [b[0] + right, b[1] + down],
                [b[0] - right, b[1] - down],
                [a[0] - right, a[1] - down],
            ];
            let plane = Plane::flat(1.0 + lifts[1] + ABOVE);
            self.faces.quad(corners, plane, self.edge);
        }
        let [low, high] = lifts;
        // What is behind those that face the light is in the shadow of the house already.
        if u + v > 0.0 && high > low {
            let corners = [(a, low), (b, low), (b, high), (a, high)];
            let corners = corners.map(|(p, lift)| self.shadow(p, lift));
            self.shade.faces.quad(corners, Plane::flat(0.0), 0);
        }
        if let Some(plane) = self.projection.wall(a, [u, v], lifts) {
            let corners = [(a, low), (b, low), (b, high), (a, high)];
            let corners = corners.map(|(p, lift)| self.projection.at(p, lift));
            // The light comes from the left and the top.
            let dark = (1.0 + (u + v) * std::f32::consts::FRAC_1_SQRT_2) / 2.0;
            let color = self.theme.mix(Ink::LitWall, Ink::DarkWall, dark);
            self.faces.quad(corners, plane, solid(color));
        }
    }
}

/// The lines between the points of a ring, also the one back to its start
fn around(ring: &[[i16; 2]]) -> impl Iterator<Item = ([i16; 2], [i16; 2])> {
    let next = ring.iter().cycle().skip(1);
    ring.iter().copied().zip(next.copied())
}

/// The memory that a thread needs for some rows
struct Band {
    /// How high it is at each sample, and its color
    heights: Vec<f32>,
    colors: Vec<u32>,
    edges: Vec<Edge>,
    crossed: Vec<f32>,
}

impl Band {
    fn new(length: usize) -> Self {
        Self {
            heights: vec![0.0; length],
            colors: vec![0; length],
            edges: Vec::new(),
            crossed: Vec::new(),
        }
    }

    /// Draw all faces in some rows of samples.
    fn draw(&mut self, faces: &Faces, rows: Range<usize>, width: usize) {
        self.heights.fill(0.0);
        self.colors.fill(0);
        for face in &faces.faces {
            let own = face.rows(&rows);
            if own.is_empty() {
                continue;
            }
            let near = faces.edges[face.edges.clone()]
                .iter()
                .filter(|e| e.bottom > rows.start as f32 && e.top < rows.end as f32);
            self.edges.clear();
            self.edges.extend(near);
            let Plane { right, down, start } = face.plane;
            let (heights, colors) = (&mut self.heights, &mut self.colors);
            fill(
                &self.edges,
                own,
                width,
                &mut self.crossed,
                |row, columns| {
                    let from = (row - rows.start) * width;
                    let heights = &mut heights[from..][columns.clone()];
                    let colors = &mut colors[from..][columns.clone()];
                    let first = start + down * (row as f32 + 0.5) + right * 0.5;
                    for ((column, height), color) in columns.zip(heights).zip(colors) {
                        // This can be done for several at a time, which it can't for larger numbers.
                        let new = first + right * (column as i32) as f32;
                        let is_above = new > *height;
                        *height = if is_above { new } else { *height };
                        *color = if is_above { face.color } else { *color };
                    }
                },
            );
        }
    }

    /// Put a row into the picture, whose colors are blue, green, red and alpha.
    fn finish(
        &self,
        row: usize,
        width: usize,
        samples: usize,
        shadow: impl Fn(usize) -> f32,
        pixels: &mut [u8],
    ) {
        let count = (samples * samples) as u32;
        for (x, pixel) in pixels.chunks_exact_mut(4).enumerate() {
            let mut sums = [0_u32; 4];
            for y in 0..samples {
                let from = (row * samples + y) * width + x * samples;
                for color in &self.colors[from..from + samples] {
                    for (sum, part) in sums.iter_mut().zip(color.to_le_bytes()) {
                        *sum += u32::from(part);
                    }
                }
            }
            for (to, sum) in pixel.iter_mut().zip(sums) {
                *to = ((sum + count / 2) / count) as u8;
            }
            // The shadow is black, so it only covers.
            let free = 255 - pixel[3];
            if free > 0 {
                pixel[3] += (shadow(x) * f32::from(free) + 0.5) as u8;
            }
        }
    }
}

/// Draw houses, with nothing where the ground is. The colors are multiplied by how much is covered.
pub fn draw(scene: &Scene, data: &[(Tile, Arc<Shapes>)], quality: Quality, pixels: &mut [u8]) {
    let samples = quality.samples as usize;
    let (width, height) = scene.pixels(quality);
    let density = scene.density(quality) * f64::from(quality.samples);
    let columns = width * samples;
    let mut builder = Builder::new(scene, density, [columns, height * samples]);
    let Scene { camera, size, .. } = scene;
    let world = camera.scale();
    for (tile, shapes) in data {
        let count = f64::from(tile.z).exp2();
        let start = |tile: i64, place: f64, size: f64, middle: f64| {
            ((tile as f64 / count - place) * world + size / 2.0 - middle) * density
        };
        let left = start(tile.x, camera.x, size.0, scene.middle.0);
        let top = start(tile.y, camera.y, size.1, scene.middle.1);
        let unit = world / count / EXTENT * density;
        let place = |[x, y]: [i16; 2]| {
            let along = |start: f64, at: i16| (start + f64::from(at) * unit) as f32;
            [along(left, x), along(top, y)]
        };
        for house in shapes.houses.iter().filter(|h| !h.is_outline) {
            builder.add(house, place);
        }
    }
    let Builder { faces, shade, .. } = builder;
    let shadow = Shadow {
        squares: &shade.squares(),
        width: shade.width,
        height: shade.height,
        start: shade.start,
        density: scene.density(quality),
    };
    let dark = SHADOWS[usize::from(scene.theme.is_dark)];
    let bands = pixels[..width * height * 4].chunks_mut(width * 4 * ROWS);
    let bands = Mutex::new(bands.enumerate());
    let work = || {
        let mut band = Band::new(columns * ROWS * samples);
        loop {
            let next = bands.lock().expect("nobody panics with it").next();
            let Some((i, pixels)) = next else {
                break;
            };
            let first = i * ROWS;
            let last = (first + ROWS).min(height);
            band.draw(&faces, first * samples..last * samples, columns);
            for (row, pixels) in pixels.chunks_exact_mut(width * 4).enumerate() {
                let shadow = shadow.row(first + row);
                band.finish(row, columns, samples, |x| shadow(x) * dark, pixels);
            }
        }
    };
    let threads = std::thread::available_parallelism().map_or(1, usize::from);
    std::thread::scope(|scope| {
        for _ in 1..threads.min(THREADS) {
            scope.spawn(work);
        }
        work();
    });
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;
    use crate::mvt::Shape;
    use crate::paint::tests::dense;
    use crate::shapes::tests::{TILE as VILLAGE, shapes};

    /// Its left and top are in the middle of the world.
    const TILE: Tile = Tile {
        z: 14,
        x: 1 << 13,
        y: 1 << 13,
    };
    const QUALITY: Quality = Quality {
        divider: 1,
        samples: 2,
    };
    /// Where the middle of the window is in the picture
    const MIDDLE: (usize, usize) = (264, 214);

    /// So many units from the start of the tile. Two of them are a pixel.
    fn scene(x: f64, y: f64) -> Scene {
        let at = |units: f64| 0.5 + units / EXTENT / f64::from(TILE.z).exp2();
        Scene {
            camera: Camera {
                x: at(x),
                y: at(y),
                zoom: 17.0,
            },
            size: (400.0, 300.0),
            middle: (200.0, 150.0),
            scale: 1.0,
            theme: Theme::default(),
            is_slanted: false,
        }
    }

    fn house(parts: &[&[[i16; 2]]], top: f32) -> House {
        House {
            piece: Shape::of(parts).into(),
            top,
            base: 0.0,
            is_outline: false,
        }
    }

    fn square([left, top, right, bottom]: [i16; 4]) -> [[i16; 2]; 4] {
        [[left, top], [right, top], [right, bottom], [left, bottom]]
    }

    fn tile_of(houses: Vec<House>) -> Arc<Shapes> {
        Arc::new(Shapes {
            houses,
            ..Shapes::default()
        })
    }

    fn drawn(scene: &Scene, data: &[(Tile, Arc<Shapes>)]) -> Vec<u8> {
        let (width, height) = scene.pixels(QUALITY);
        let mut pixels = vec![9; width * height * 4];
        draw(scene, data, QUALITY, &mut pixels);
        pixels
    }

    /// So far from the middle of the window
    fn pixel(pixels: &[u8], x: i32, y: i32) -> [u8; 4] {
        let along = |middle: usize, by: i32| (middle as i32 + by) as usize;
        let at = along(MIDDLE.1, y) * 2 * MIDDLE.0 + along(MIDDLE.0, x);
        let [b, g, r, a] = [0, 1, 2, 3].map(|i| pixels[at * 4 + i]);
        [r, g, b, a]
    }

    fn wall(dark: f32) -> [u8; 4] {
        let [r, g, b] = Theme::default().mix(Ink::LitWall, Ink::DarkWall, dark);
        [r, g, b, 255]
    }

    fn roof() -> [u8; 4] {
        let [r, g, b] = Theme::default().color(Ink::House);
        [r, g, b, 255]
    }

    #[test]
    fn one_house() {
        let mut scene = scene(2048.0, 2048.0);
        // From 100 to 150 pixels to the right, and 50 high
        let data = [(
            TILE,
            tile_of(vec![house(&[&square([2248, 1998, 2348, 2098])], 60.0)]),
        )];
        let pixels = drawn(&scene, &data);
        assert_eq!(pixel(&pixels, 86, 0), [0; 4], "the ground");
        assert_eq!(pixel(&pixels, 104, 0), wall(0.146), "it faces the light");
        assert_eq!(pixel(&pixels, 136, 0), roof());
        assert_eq!(pixel(&pixels, 155, 0), roof(), "it is moved away");
        let [r, g, b, a] = pixel(&pixels, 146, 32);
        assert!([r, g, b] == [0; 3] && (10..30).contains(&a), "a shadow");

        scene.is_slanted = true;
        let pixels = drawn(&scene, &data);
        assert_eq!(pixel(&pixels, 125, 16), wall(0.854), "it faces away");
        assert_eq!(pixel(&pixels, 125, -35), roof());
        assert_eq!(pixel(&pixels, 155, 0)[..3], [0; 3], "not to the side");
    }

    #[test]
    fn courtyards() {
        let mut hole = square([1948, 1948, 2148, 2148]);
        hole.reverse();
        let parts: [&[[i16; 2]]; 2] = [&square([1748, 1848, 2348, 2248]), &hole];
        let data = [(TILE, tile_of(vec![house(&parts, 60.0)]))];
        let pixels = drawn(&scene(2048.0, 2048.0), &data);
        assert_eq!(pixel(&pixels, 0, 0), [0; 4]);
        // One can see all walls around it, as one looks into it.
        assert_eq!(pixel(&pixels, 52, 0), wall(0.146));
        assert_eq!(pixel(&pixels, -52, 0), wall(0.854));
        assert_eq!(pixel(&pixels, 75, 0), roof());
    }

    #[test]
    fn the_highest_wins() {
        let high = house(&[&square([2128, 1998, 2228, 2098])], 200.0);
        let low = house(&[&square([2250, 1998, 2300, 2098])], 10.0);
        let scene = scene(2048.0, 2048.0);
        let one = drawn(&scene, &[(TILE, tile_of(vec![high.clone(), low.clone()]))]);
        let two = drawn(&scene, &[(TILE, tile_of(vec![low, high]))]);
        assert!(one == two, "their order doesn't matter");
        assert_eq!(pixel(&one, 104, 0), roof());
        assert_eq!(pixel(&one, 45, 0), wall(0.146));
    }

    #[test]
    fn no_seams_between_tiles() {
        let next = Tile {
            x: TILE.x + 1,
            ..TILE
        };
        let scene = scene(4000.0, 300.0);
        let whole = house(
            &[&[[4000, 100], [4196, 100], [4190, 200], [4000, 200]]],
            40.0,
        );
        let whole = drawn(&scene, &[(TILE, tile_of(vec![whole]))]);
        let left = house(&[&square([4000, 100, 4160, 200])], 40.0);
        let right = house(&[&[[-64, 100], [100, 100], [94, 200], [-64, 200]]], 40.0);
        let both = [(TILE, tile_of(vec![left])), (next, tile_of(vec![right]))];
        let both = drawn(&scene, &both);
        let is_other = |(a, b): &(&[u8], &[u8])| a.iter().zip(*b).any(|(a, b)| a.abs_diff(*b) > 2);
        let others = whole.chunks(4).zip(both.chunks(4)).filter(is_other);
        // Numbers are rounded a bit differently.
        assert!(others.count() < 10);
    }

    #[test]
    fn they_grow() {
        let mut scene = scene(2048.0, 2048.0);
        assert_eq!(scene.growth(), 1.0);
        scene.camera.zoom = 15.75;
        assert_eq!(scene.growth(), 0.5);
        scene.camera.zoom = FROM;
        assert_eq!(scene.growth(), 0.0);
        let data = [(
            TILE,
            tile_of(vec![house(&[&square([2348, 1948, 2648, 2148])], 60.0)]),
        )];
        let pixels = drawn(&scene, &data);
        let walls = [0.146, 0.5, 0.854].map(wall);
        let mut all = pixels.chunks(4).map(|p| [p[2], p[1], p[0], p[3]]);
        assert!(all.clone().any(|p| p == roof()));
        assert!(!all.any(|p| walls.contains(&p)), "they are flat at first");
    }

    #[test]
    fn outlines_and_nonsense() {
        let mut outline = house(&[&square([1948, 1948, 2148, 2148])], 60.0);
        outline.is_outline = true;
        let mut upside_down = house(&[&square([1948, 1948, 2148, 2148])], 0.0);
        upside_down.base = 1000.0;
        let line = house(&[&[[1948, 1948], [2148, 2148]], &[[0, 0]]], 10.0);
        let scene = scene(2048.0, 2048.0);
        let pixels = drawn(&scene, &[(TILE, tile_of(vec![outline]))]);
        assert!(pixels.iter().all(|p| *p == 0));
        drawn(&scene, &[(TILE, tile_of(vec![upside_down, line]))]);
    }

    /// `cargo test -p byo-maps how_fast -- --nocapture`, with `BYO_MAPS_PICTURES=/tmp/maps` for pictures
    #[test]
    fn how_fast() {
        let folder = std::env::var_os("BYO_MAPS_PICTURES").map(std::path::PathBuf::from);
        let count = f64::from(VILLAGE.z).exp2();
        let town = Arc::new(dense());
        for (name, shapes) in [("village", Arc::new(shapes())), ("town", town)] {
            for (zoom, is_dark, is_slanted) in [
                (16.0, false, false),
                (17.0, true, false),
                (17.0, false, true),
            ] {
                let theme = Theme {
                    is_dark,
                    is_quiet: false,
                };
                let scene = Scene {
                    camera: Camera {
                        x: (VILLAGE.x as f64 + 0.11) / count,
                        y: (VILLAGE.y as f64 + 0.23) / count,
                        zoom,
                    },
                    size: (1000.0, 680.0),
                    middle: (500.0, 340.0),
                    scale: 2.0,
                    theme,
                    is_slanted,
                };
                let data = [(VILLAGE, shapes.clone())];
                for quality in [Quality::quick(2), Quality::best(2.0)] {
                    let (width, height) = scene.pixels(quality);
                    let mut pixels = vec![0; width * height * 4];
                    let start = Instant::now();
                    draw(&scene, &data, quality, &mut pixels);
                    let took = start.elapsed();
                    println!("{name} with walls at {zoom}, {quality:?}: {took:?}");
                    assert!(took.as_secs() < 5);
                    let Some(folder) = &folder else {
                        continue;
                    };
                    let ground = theme.color(Ink::Ground);
                    let rgba = pixels.chunks(4).flat_map(|p| {
                        let free = 255 - u32::from(p[3]);
                        let on = |i: usize| p[2 - i] + (u32::from(ground[i]) * free / 255) as u8;
                        [on(0), on(1), on(2), 255]
                    });
                    let picture = byo_kit::icons::Picture {
                        width: width as u32,
                        height: height as u32,
                        rgba: rgba.collect(),
                    };
                    let file = format!(
                        "{name}-walls-{zoom}-{is_dark}-{is_slanted}-{}.png",
                        quality.divider
                    );
                    std::fs::create_dir_all(folder).unwrap();
                    std::fs::write(folder.join(file), picture.to_png().unwrap()).unwrap();
                }
            }
        }
    }
}
