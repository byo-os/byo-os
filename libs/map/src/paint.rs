//! Draws a tile of the map from its shapes: the ground with streets in one picture, and buildings in another one
//! that is in front of it.

use byo_kit::icons::Picture;
use tiny_skia::{
    Color, FillRule, LineCap, LineJoin, Paint, Path, PathBuilder, Pixmap, Stroke, StrokeDash,
    Transform,
};

use crate::geo::SIDE;
use crate::mvt::EXTENT;
use crate::shapes::{Height, Piece, Shapes, Way};
use crate::style::{self, AREAS, Ink, LINES, Theme};
use crate::tiles::Tile;

/// Corners that are closer than this in pixels are left out, as nobody would see them.
const CLOSE: f32 = 0.5;

/// What the pictures depend on, apart from the tile
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Look {
    pub theme: Theme,
    /// How many pixels of the screen one is
    pub scale: f32,
}

impl Default for Look {
    fn default() -> Self {
        Self {
            theme: Theme::default(),
            scale: 1.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Part {
    Ground,
    Houses,
    /// Those are meshes for the GPU, one for all that is made from the same data.
    Walls,
}

/// Where a tile is in the one with its data
struct View {
    /// How many pixels a unit is
    scale: f32,
    /// In pixels
    left: f32,
    top: f32,
    side: f32,
}

impl View {
    fn new(tile: Tile, side: f32) -> Self {
        let source = tile.source();
        let up = tile.z - source.z;
        let start = |at: i64, source: i64| (at - (source << up)) as f32 * side;
        Self {
            scale: side * f32::from(up).exp2() / EXTENT as f32,
            left: start(tile.x, source.x),
            top: start(tile.y, source.y),
            side,
        }
    }

    fn at(&self, [x, y]: [i16; 2]) -> (f32, f32) {
        (
            f32::from(x) * self.scale - self.left,
            f32::from(y) * self.scale - self.top,
        )
    }

    /// Whether something with a line of this width can be seen
    fn has(&self, piece: &Piece, width: f32) -> bool {
        let [left, top, right, bottom] = piece.bounds;
        let (from, to) = (self.at([left, top]), self.at([right, bottom]));
        let end = self.side + width;
        to.0 >= -width && to.1 >= -width && from.0 <= end && from.1 <= end
    }

    fn path<'a>(
        &self,
        pieces: impl Iterator<Item = &'a Piece>,
        width: f32,
        is_closed: bool,
    ) -> Option<Path> {
        let mut path = PathBuilder::new();
        for piece in pieces.filter(|p| self.has(p, width)) {
            for part in piece.shape.parts() {
                self.add(&mut path, part, is_closed);
            }
        }
        path.finish()
    }

    fn add(&self, path: &mut PathBuilder, part: &[[i16; 2]], is_closed: bool) {
        let Some((first, rest)) = part.split_first() else {
            return;
        };
        let mut last = self.at(*first);
        path.move_to(last.0, last.1);
        for (i, next) in rest.iter().enumerate() {
            let at = self.at(*next);
            let is_near = (at.0 - last.0).abs() + (at.1 - last.1).abs() < CLOSE;
            if is_near && i + 1 < rest.len() {
                continue;
            }
            path.line_to(at.0, at.1);
            last = at;
        }
        if is_closed {
            path.close();
        }
    }
}

struct Canvas {
    pixels: Pixmap,
    view: View,
    look: Look,
}

fn paint([r, g, b]: [u8; 3]) -> Paint<'static> {
    let mut paint = Paint::default();
    paint.set_color_rgba8(r, g, b, 255);
    paint.anti_alias = true;
    paint
}

impl Canvas {
    fn new(tile: Tile, look: Look) -> Option<Self> {
        let side = (SIDE as f32 * look.scale).round().clamp(1.0, 2048.0);
        Some(Self {
            pixels: Pixmap::new(side as u32, side as u32)?,
            view: View::new(tile, side),
            look,
        })
    }

    fn fill(&mut self, path: &Path, color: [u8; 3]) {
        let paint = paint(color);
        let rule = FillRule::Winding;
        self.pixels
            .fill_path(path, &paint, rule, Transform::identity(), None);
    }

    /// The width is in px.
    fn stroke(&mut self, path: &Path, ink: Ink, width: f32, cap: LineCap, dash: Option<[f32; 2]>) {
        let scale = self.look.scale;
        let dash = dash.and_then(|d| StrokeDash::new(d.map(|d| d * scale).to_vec(), 0.0));
        let stroke = Stroke {
            width: width * scale,
            line_cap: cap,
            line_join: LineJoin::Round,
            dash,
            ..Stroke::default()
        };
        let paint = paint(self.look.theme.color(ink));
        self.pixels
            .stroke_path(path, &paint, &stroke, Transform::identity(), None);
    }

    /// All lines at the same height, with their edges below all of them, so that streets run into each other
    fn lines(&mut self, lines: &[(Way, Piece)], level: u8) {
        let ways = lines.chunk_by(|a, b| a.0 == b.0).filter_map(|same| {
            let way = same[0].0;
            let row = &LINES[way.row];
            let narrow = if way.is_ramp { style::RAMP } else { 1.0 };
            let width = style::at(row.width, f32::from(level)) * narrow;
            let around = (width / 2.0 + style::EDGE) * self.look.scale + 1.0;
            let is_there = level >= row.from && !self.look.theme.hides(row.layer());
            let pieces = same.iter().map(|l| &l.1).filter(|_| is_there);
            let path = self.view.path(pieces, around, false)?;
            Some((way, row, width, path))
        });
        let ways: Vec<_> = ways.collect();
        for (way, row, width, path) in &ways {
            let is_there = level >= style::EDGES_FROM && way.height != Height::Tunnel;
            let Some(edge) = row.edge.filter(|_| is_there) else {
                continue;
            };
            // That of a bridge would go over the street at its end.
            let cap = match way.height {
                Height::Bridge => LineCap::Butt,
                _ => LineCap::Round,
            };
            self.stroke(path, edge, width + 2.0 * style::EDGE, cap, None);
        }
        for (way, row, width, path) in &ways {
            let ink = match way.height {
                Height::Tunnel => Ink::Tunnel,
                _ => row.ink,
            };
            let cap = match row.dash {
                Some(_) => LineCap::Butt,
                None => LineCap::Round,
            };
            self.stroke(path, ink, *width, cap, row.dash);
        }
    }

    fn finish(self) -> Picture {
        let (width, height) = (self.pixels.width(), self.pixels.height());
        let rgba = self.pixels.take_demultiplied();
        // There is a lot of sea, which doesn't have to be sent.
        let (width, height, rgba) = match rgba.chunks_exact(4).all(|p| p == &rgba[..4]) {
            true => (1, 1, rgba[..4].to_vec()),
            false => (width, height, rgba),
        };
        Picture {
            width,
            height,
            rgba,
        }
    }
}

fn ground(shapes: &Shapes, tile: Tile, look: Look) -> Option<Picture> {
    let mut canvas = Canvas::new(tile, look)?;
    let [r, g, b] = look.theme.color(Ink::Ground);
    canvas.pixels.fill(Color::from_rgba8(r, g, b, 255));
    for same in shapes.areas.chunk_by(|a, b| a.0 == b.0) {
        let row = &AREAS[same[0].0];
        let is_there = tile.z >= row.from && !look.theme.hides(row.layer());
        let pieces = same.iter().map(|a| &a.1).filter(|_| is_there);
        if let Some(path) = canvas.view.path(pieces, 0.0, true) {
            canvas.fill(&path, look.theme.color(row.ink));
        }
    }
    let heights = shapes.lines.chunk_by(|a, b| a.0.height == b.0.height);
    heights.for_each(|lines| canvas.lines(lines, tile.z));
    Some(canvas.finish())
}

fn houses(shapes: &Shapes, tile: Tile, look: Look) -> Option<Picture> {
    if tile.z < style::HOUSES_FROM {
        return None;
    }
    let mut canvas = Canvas::new(tile, look)?;
    let pieces = shapes.houses.iter().map(|h| &h.piece);
    let path = canvas.view.path(pieces, 0.0, true)?;
    // Tiles overlap a bit while zooming, so there would be lines if one could see through houses.
    let share = style::at(style::HOUSES, f32::from(tile.z));
    canvas.fill(&path, look.theme.mix(Ink::Ground, Ink::House, share));
    if tile.z >= style::HOUSE_EDGES_FROM {
        canvas.stroke(&path, Ink::HouseEdge, 0.6, LineCap::Butt, None);
    }
    Some(canvas.finish())
}

/// The picture of a tile, from the data of its [source](Tile::source). There may be nothing to see.
pub fn draw(part: Part, shapes: &Shapes, tile: Tile, look: Look) -> Option<Picture> {
    match part {
        Part::Ground => ground(shapes, tile, look),
        Part::Houses => houses(shapes, tile, look),
        Part::Walls => None,
    }
}

#[cfg(test)]
pub mod tests {
    use std::time::Instant;

    use super::*;
    use crate::shapes::tests::{DATA, TILE, shapes};

    const LARGE: Look = Look {
        theme: Theme::new(false, false),
        scale: 2.0,
    };

    /// The tile of a level at the left and top of the one with the data, and so many further
    fn tile(z: u8, x: i64, y: i64) -> Tile {
        let up = z - TILE.z;
        Tile {
            z,
            x: (TILE.x << up) + x,
            y: (TILE.y << up) + y,
        }
    }

    fn pixel(picture: &Picture, x: u32, y: u32) -> [u8; 3] {
        let at = ((y * picture.width + x) * 4) as usize;
        [0, 1, 2].map(|i| picture.rgba[at + i])
    }

    #[test]
    fn a_village() {
        let shapes = shapes();
        let picture = draw(Part::Ground, &shapes, tile(15, 0, 1), LARGE).unwrap();
        assert_eq!((picture.width, picture.height), (512, 512));
        let water = LARGE.theme.color(Ink::Water);
        assert_eq!(pixel(&picture, 256, 500), water, "the sea is in the south");
        assert_ne!(pixel(&picture, 256, 10), water);
        let picture = draw(Part::Ground, &shapes, tile(15, 0, 0), LARGE).unwrap();
        let streets = picture.rgba.chunks(4).filter(|p| p[..3] == [255; 3]);
        assert!(streets.count() > 500);

        // Far out, all of it is one color.
        let sea = draw(Part::Ground, &shapes, tile(17, 4, 7), LARGE).unwrap();
        assert_eq!((sea.width, pixel(&sea, 0, 0)), (1, water));
    }

    #[test]
    fn buildings_are_on_their_own() {
        let shapes = shapes();
        let house = draw(Part::Houses, &shapes, tile(16, 0, 1), LARGE).unwrap();
        assert!(house.rgba.chunks(4).any(|p| p[3] == 0));
        let color = LARGE.theme.color(Ink::House);
        assert!(house.rgba.chunks(4).any(|p| p[3] == 255 && p[..3] == color));
        assert!(draw(Part::Houses, &shapes, tile(17, 4, 7), LARGE).is_none());
        assert!(draw(Part::Houses, &shapes, tile(14, 0, 0), LARGE).is_none());
    }

    #[test]
    fn other_looks() {
        let shapes = Shapes::default();
        for (is_dark, is_quiet) in [(false, true), (true, false), (true, true)] {
            let theme = Theme::new(is_dark, is_quiet);
            let look = Look { theme, scale: 1.25 };
            let empty = draw(Part::Ground, &shapes, tile(15, 0, 0), look).unwrap();
            assert_eq!(pixel(&empty, 0, 0), theme.color(Ink::Ground));
        }
    }

    /// A town that is far more dense than the village: all of it 12 times, a bit further each time
    pub fn dense() -> Shapes {
        let mut all = shapes();
        let (lines, houses) = (all.lines.clone(), all.houses.clone());
        let move_by = |piece: &Piece, by: i16| {
            let mut shape = piece.shape.clone();
            shape.points.iter_mut().for_each(|p| p[1] += by);
            Piece::from(shape)
        };
        for by in (1..12).map(|i| i * 90) {
            let more = lines.iter().map(|(way, piece)| (*way, move_by(piece, by)));
            all.lines.extend(more);
            let more = houses.iter().cloned().map(|mut house| {
                house.piece = move_by(&house.piece, by);
                house
            });
            all.houses.extend(more);
        }
        all.lines.sort_by_key(|l| l.0);
        all
    }

    /// How long it takes: `cargo test -p byo-map how_fast -- --nocapture`. With `BYO_MAPS_PICTURES=/tmp/maps`, the
    /// pictures are written there, to look at them.
    #[test]
    fn how_fast() {
        let start = Instant::now();
        let village = shapes();
        println!("reading {} bytes: {:?}", DATA.len(), start.elapsed());
        let folder = std::env::var_os("BYO_MAPS_PICTURES").map(std::path::PathBuf::from);
        for (name, shapes) in [("village", &village), ("town", &dense())] {
            for (part, z) in [
                (Part::Ground, 15),
                (Part::Ground, 16),
                (Part::Ground, 18),
                (Part::Houses, 16),
            ] {
                let start = Instant::now();
                let picture = draw(part, shapes, tile(z, 0, 1), LARGE);
                println!("{name}, {part:?} at {z}: {:?}", start.elapsed());
                assert!(start.elapsed().as_secs() < 5);
                if let (Some(folder), Some(picture)) = (&folder, picture) {
                    let png = picture.to_png().unwrap();
                    std::fs::create_dir_all(folder).unwrap();
                    std::fs::write(folder.join(format!("{name}-{part:?}-{z}.png")), png).unwrap();
                }
            }
        }
    }
}
