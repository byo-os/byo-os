//! The map itself: tiles as views with a picture, and a route on top of them.
//!
//! All tiles of a zoom level are in one view, and moving or zooming only changes how that one is
//! placed and scaled.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use byo::Prop;
use byo_kit::out::{Image, val};
use byo_kit::page::Page;

use crate::geo::{Camera, Point, SIDE};
use crate::line::{self, Piece};
use crate::tiles::{self, Tile};

/// How many pictures are kept in memory. Each has 256 kB.
const KEPT: usize = 320;
/// The views for levels, from the largest to the smallest tiles
pub const LEVELS: u8 = 23;
/// How wide the line of a route is
const WIDE: f64 = 6.0;

type At = (f64, f64);

struct Held {
    /// There is none if the server has none.
    image: Option<Image>,
    used: u64,
}

#[derive(Default)]
struct Level {
    origin: (i64, i64),
    /// Tiles aren't scaled. Otherwise they are a bit larger, or there would be gaps between them.
    is_exact: bool,
    placed: (f64, At),
    tiles: BTreeSet<Tile>,
}

/// What a route was drawn for
struct Drawn {
    camera: Camera,
    size: At,
}

#[derive(Default)]
pub struct Canvas {
    images: HashMap<Tile, Held>,
    levels: BTreeMap<u8, Level>,
    /// Their pictures are other ones than before.
    changed: HashSet<Tile>,
    time: u64,
    line: Vec<Point>,
    drawn: Option<Drawn>,
    pieces: usize,
}

fn place(scale: f64, at: At) -> [Prop; 3] {
    [
        val("scale", format!("{scale:.6}")),
        val("translate-x", format!("{:.2}", at.0)),
        val("translate-y", format!("{:.2}", at.1)),
    ]
}

fn view_of(tile: Tile) -> String {
    format!("t{}_{}_{}", tile.z, tile.x, tile.y)
}

fn draw_piece(i: usize, piece: &Piece, page: &mut Page) {
    let length = piece.length + WIDE;
    let props = [
        val("class", "absolute rounded-full bg-accent"),
        val("left", format!("{:.2}", piece.middle.0 - length / 2.0)),
        val("top", format!("{:.2}", piece.middle.1 - WIDE / 2.0)),
        val("width", format!("{length:.2}")),
        val("height", WIDE.to_string()),
        val("rotate", format!("{:.2}", piece.turn)),
    ];
    page.put("view", &format!("piece{i}"), &props);
}

impl Canvas {
    /// The views that all of it is in
    pub fn window(page: &mut Page) {
        for level in 0..LEVELS {
            let props = [val("class", "absolute left-0 top-0 w-0 h-0")];
            page.put("view", &format!("level{level}"), &props);
        }
        let props = [val("class", "absolute left-0 top-0 w-0 h-0")];
        page.put("view", "route", &props);
    }

    /// A picture has come. Returns the one that it replaces, for when nothing shows it any more.
    pub fn put(&mut self, tile: Tile, image: Option<Image>) -> Option<Image> {
        let used = self.time;
        self.changed.insert(tile);
        self.images.insert(tile, Held { image, used })?.image
    }

    fn has(&self, tile: Tile) -> bool {
        let held = self.images.get(&tile.wrapped());
        held.is_some_and(|h| h.image.is_some())
    }

    /// All pictures are for something else now.
    pub fn clear(&mut self) -> Vec<Image> {
        let all = std::mem::take(&mut self.images);
        all.into_values().filter_map(|h| h.image).collect()
    }

    pub fn set_line(&mut self, line: Vec<Point>) {
        self.line = line;
        self.drawn = None;
    }

    pub fn draw(&mut self, camera: &Camera, size: At, most: u8, page: &mut Page) {
        self.time += 1;
        let visible = tiles::visible(camera, size, tiles::level(camera.zoom, most));
        let shown = tiles::shown(&visible, |t| self.has(t));
        for tile in &shown {
            if let Some(held) = self.images.get_mut(&tile.wrapped()) {
                held.used = self.time;
            }
        }
        let mut levels: BTreeMap<u8, BTreeSet<Tile>> = BTreeMap::new();
        for tile in shown {
            levels.entry(tile.z).or_default().insert(tile);
        }
        for level in self.levels.keys() {
            levels.entry(*level).or_default();
        }
        for (z, wanted) in levels {
            self.draw_level(z, wanted, camera, size, page);
        }
        self.changed.clear();
        self.draw_route(camera, size, page);
    }

    fn draw_level(
        &mut self,
        z: u8,
        wanted: BTreeSet<Tile>,
        camera: &Camera,
        size: At,
        page: &mut Page,
    ) {
        let level = self.levels.entry(z).or_default();
        for gone in level.tiles.difference(&wanted) {
            page.remove("view", &view_of(*gone));
        }
        if wanted.is_empty() {
            self.levels.remove(&z);
            return;
        }
        let id = format!("level{z}");
        let origin = tiles::origin(camera, z);
        let placed = tiles::placed(camera, size, z, origin);
        let is_exact = placed.0 == 1.0;
        let is_other = (origin, is_exact) != (level.origin, level.is_exact);
        let new = wanted.iter().filter(|t| {
            is_other || !level.tiles.contains(*t) || self.changed.contains(&t.wrapped())
        });
        let new: Vec<Tile> = new.copied().collect();
        if placed != level.placed || level.tiles.is_empty() {
            page.patch("view", &id, &place(placed.0, placed.1));
        }
        if !new.is_empty() {
            let side = if is_exact { SIDE } else { SIDE + 0.5 };
            page.patch_with("view", &id, |page| {
                for tile in new {
                    let held = self.images.get(&tile.wrapped());
                    let Some(image) = held.and_then(|h| h.image.as_ref()) else {
                        continue;
                    };
                    let at = |tile: i64, origin: i64| ((tile - origin) as f64 * SIDE).to_string();
                    let props = [
                        val("class", "absolute"),
                        val("left", at(tile.x, origin.0)),
                        val("top", at(tile.y, origin.1)),
                        val("width", side.to_string()),
                        val("height", side.to_string()),
                        image.prop("background-image"),
                    ];
                    page.put("view", &view_of(tile), &props);
                }
            });
        }
        *level = Level {
            origin,
            is_exact,
            placed,
            tiles: wanted,
        };
    }

    fn draw_route(&mut self, camera: &Camera, size: At, page: &mut Page) {
        let moved = |drawn: &Drawn| {
            let corner = drawn.camera.to_world((0.0, 0.0), size);
            let scale = camera.scale() / drawn.camera.scale();
            (scale, camera.to_screen(corner, size))
        };
        // Around the window, as much is drawn as in it.
        let is_enough = self.drawn.as_ref().is_some_and(|drawn| {
            let (scale, at) = moved(drawn);
            let covers =
                |at: f64, size: f64| at - size * scale <= 0.0 && at + 2.0 * size * scale >= size;
            drawn.size == size
                && (0.75..1.5).contains(&scale)
                && covers(at.0, size.0)
                && covers(at.1, size.1)
        });
        if !is_enough {
            let pieces = line::pieces(&self.line, camera, size);
            for i in pieces.len()..self.pieces {
                page.remove("view", &format!("piece{i}"));
            }
            self.pieces = pieces.len();
            self.drawn = Some(Drawn {
                camera: *camera,
                size,
            });
            if !pieces.is_empty() {
                page.patch_with("view", "route", |page| {
                    for (i, piece) in pieces.iter().enumerate() {
                        draw_piece(i, piece, page);
                    }
                });
            }
        }
        if let Some(drawn) = self.drawn.as_ref().filter(|_| self.pieces > 0) {
            let (scale, at) = moved(drawn);
            page.patch("view", "route", &place(scale, at));
        }
    }

    /// Those that haven't been seen for the longest time, if there are too many
    pub fn forget(&mut self) -> Vec<(Tile, Option<Image>)> {
        if self.images.len() <= KEPT {
            return Vec::new();
        }
        let mut old: Vec<(u64, Tile)> = self
            .images
            .iter()
            .filter(|(_, held)| held.used < self.time)
            .map(|(tile, held)| (held.used, *tile))
            .collect();
        old.sort();
        // Some more, so that this isn't needed for each new one
        let count = self.images.len() - KEPT * 3 / 4;
        let old = old.into_iter().take(count);
        old.filter_map(|(_, tile)| Some((tile, self.images.remove(&tile)?.image)))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use byo_kit::icons::Picture;
    use byo_kit::out::{SharedOut, test_out};

    use super::*;

    const SIZE: At = (512.0, 256.0);

    struct Test {
        canvas: Canvas,
        out: SharedOut,
        take: Box<dyn Fn() -> String>,
    }

    impl Test {
        fn new() -> Self {
            let (out, take) = test_out();
            Self {
                canvas: Canvas::default(),
                out,
                take: Box::new(take),
            }
        }

        fn put(&mut self, z: u8, x: i64, y: i64) -> Option<Image> {
            let picture = Picture {
                width: 1,
                height: 1,
                rgba: vec![0; 4],
            };
            let image = self.out.lock().upload(&picture);
            (self.take)();
            self.canvas.put(Tile { z, x, y }, Some(image))
        }

        fn draw(&mut self, x: f64, y: f64, zoom: f64) -> String {
            let mut page = Page::new(());
            let camera = Camera { x, y, zoom };
            self.canvas.draw(&camera, SIZE, 19, &mut page);
            page.send(&self.out);
            (self.take)()
        }
    }

    #[test]
    fn moving_is_one_change() {
        let mut t = Test::new();
        t.put(2, 1, 1);
        let out = t.draw(0.5, 0.375, 2.0);
        assert!(out.contains("+view t2_1_1"), "{out}");
        assert!(out.contains("width=256 "), "{out}");
        assert!(!out.contains("t2_2_1"), "it isn't there yet: {out}");
        let out = t.draw(0.49, 0.375, 2.0);
        assert!(out.contains("@view level2 scale=1.000000"), "{out}");
        assert!(!out.contains("+view"), "{out}");
        assert_eq!(t.draw(0.49, 0.375, 2.0), "", "nothing has changed");
        t.put(2, 2, 1);
        let out = t.draw(0.49, 0.375, 2.0);
        assert!(
            out.contains("+view t2_2_1") && !out.contains("t2_1_1"),
            "{out}"
        );
    }

    #[test]
    fn others_are_scaled() {
        let mut t = Test::new();
        t.put(2, 1, 1);
        t.draw(0.5, 0.375, 2.0);
        // Zooming in, the old ones are larger until the new ones are there.
        let out = t.draw(0.45, 0.375, 2.6);
        assert!(out.contains("@view level2 scale=1.515717"), "{out}");
        assert!(out.contains("width=256.5"), "without gaps: {out}");
        for tile in tiles::visible(
            &Camera {
                x: 0.45,
                y: 0.375,
                zoom: 2.6,
            },
            SIZE,
            3,
        ) {
            t.put(tile.z, tile.x, tile.y);
        }
        let out = t.draw(0.45, 0.375, 2.6);
        assert!(
            out.contains("-view t2_1_1") && out.contains("+view t3_3_3"),
            "{out}"
        );
    }

    #[test]
    fn a_newer_picture() {
        let mut t = Test::new();
        assert_eq!(t.put(0, 0, 0), None);
        t.draw(0.5, 0.5, 0.0);
        assert!(t.put(0, 0, 0).is_some());
        let out = t.draw(0.5, 0.5, 0.0);
        assert!(out.contains("+view t0_0_0"), "{out}");
        assert!(out.contains("+view t0_-1_0"), "the world goes on: {out}");
    }

    #[test]
    fn not_too_many() {
        let mut t = Test::new();
        for x in 0..KEPT as i64 {
            t.put(9, x, 100);
        }
        assert!(t.canvas.forget().is_empty());
        t.put(2, 1, 1);
        t.draw(0.5, 0.375, 2.0);
        let gone = t.canvas.forget();
        assert!(gone.len() > 50 && gone.iter().all(|(t, _)| t.z == 9));
        assert!(t.canvas.has(Tile { z: 2, x: 1, y: 1 }));
        assert_eq!(t.canvas.clear().len(), KEPT + 1 - gone.len());
    }

    #[test]
    fn routes() {
        let mut t = Test::new();
        let line = [(0.45, 0.375), (0.5, 0.375), (0.5, 0.3)];
        let line = line.map(|(x, y)| Point { x, y }).to_vec();
        t.canvas.set_line(line);
        let out = t.draw(0.5, 0.375, 2.0);
        assert!(
            out.contains("+view piece1") && out.contains("rotate=-90"),
            "{out}"
        );
        let out = t.draw(0.51, 0.375, 2.0);
        assert!(
            !out.contains("piece") && out.contains("@view route"),
            "{out}"
        );
        let out = t.draw(0.51, 0.375, 3.0);
        assert!(out.contains("+view piece1"), "it isn't thicker: {out}");
        t.canvas.set_line(Vec::new());
        let out = t.draw(0.51, 0.375, 3.0);
        assert!(
            out.contains("-view piece0 -view") || out.contains("-view piece1"),
            "{out}"
        );
    }
}
