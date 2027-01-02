//! The map itself: tiles as views with a picture, and a route on top of them.
//!
//! All tiles of a zoom level are in one view, and moving or zooming only changes how that one is
//! placed and scaled.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use byo::Prop;
use byo_kit::out::{Image, flag, val};
use byo_kit::page::Page;

use crate::geo::{Camera, Point, SIDE};
use crate::ids::Ids;
use crate::line::{self, Piece};
use crate::paint::Part;
use crate::skyline::Skyline;
use crate::tiles::{self, Tile};

/// How much pictures may take in memory, in bytes, if there is only one map
const KEPT: usize = 160 << 20;
/// What each needs besides its pixels, so that empty ones are thrown away, too
const SMALL: usize = 1 << 10;
/// The views for levels, from the largest to the smallest tiles
pub const LEVELS: u8 = 23;
/// How wide the line of a route is
const WIDE: f64 = 6.0;

type At = (f64, f64);

struct Held {
    /// There is none if the server has none, or if there is nothing to see on it.
    image: Option<Image>,
    /// How large it is in memory
    size: usize,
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
    /// Where that is now
    placed: (f64, At),
}

/// Pictures for all of the map. There can be several in front of each other.
struct Sheet {
    ids: Ids,
    part: Part,
    images: HashMap<Tile, Held>,
    levels: BTreeMap<u8, Level>,
    /// Their pictures are other ones than before.
    changed: HashSet<Tile>,
    time: u64,
}

pub struct Canvas {
    ids: Ids,
    kept: usize,
    ground: Sheet,
    houses: Sheet,
    has_houses: bool,
    /// Those with walls are shown instead.
    is_flat_hidden: bool,
    line: Vec<Point>,
    drawn: Option<Drawn>,
    pieces: Vec<Piece>,
}

/// The props of a view that is moved and scaled
pub fn place(scale: f64, at: At) -> [Prop; 3] {
    [
        val("scale", format!("{scale:.6}")),
        val("translate-x", format!("{:.2}", at.0)),
        val("translate-y", format!("{:.2}", at.1)),
    ]
}

fn draw_piece(id: &str, piece: &Piece, page: &mut Page) {
    let length = piece.length + WIDE;
    let props = [
        val("class", "absolute rounded-full bg-accent"),
        val("left", format!("{:.2}", piece.middle.0 - length / 2.0)),
        val("top", format!("{:.2}", piece.middle.1 - WIDE / 2.0)),
        val("width", format!("{length:.2}")),
        val("height", WIDE.to_string()),
        val("rotate", format!("{:.2}", piece.turn)),
    ];
    page.put("view", id, &props);
}

impl Sheet {
    fn new(ids: Ids, part: Part) -> Self {
        Self {
            ids,
            part,
            images: HashMap::new(),
            levels: BTreeMap::new(),
            changed: HashSet::new(),
            time: 0,
        }
    }

    fn level_view(&self, level: u8) -> String {
        match self.part {
            Part::Ground => self.ids.of(&format!("level{level}")),
            Part::Houses | Part::Walls => self.ids.of(&format!("houses{level}")),
        }
    }

    fn view(&self, tile: Tile) -> String {
        let start = match self.part {
            Part::Ground => 't',
            Part::Houses | Part::Walls => 'h',
        };
        let name = format!("{start}{}_{}_{}", tile.z, tile.x, tile.y);
        self.ids.of(&name)
    }

    /// With all that it shows now
    fn window(&self, page: &mut Page) {
        for z in 0..LEVELS {
            let mut props = vec![val("class", "absolute left-0 top-0 w-0 h-0")];
            let level = self.levels.get(&z);
            props.extend(
                level
                    .into_iter()
                    .flat_map(|l| place(l.placed.0, l.placed.1)),
            );
            page.put_with("view", &self.level_view(z), &props, |page| {
                let Some(level) = level else { return };
                for tile in &level.tiles {
                    self.put_tile(*tile, level.origin, level.is_exact, page);
                }
            });
        }
    }

    fn put_tile(&self, tile: Tile, origin: (i64, i64), is_exact: bool, page: &mut Page) {
        let held = self.images.get(&tile.wrapped());
        let Some(image) = held.and_then(|h| h.image.as_ref()) else {
            return;
        };
        let side = if is_exact { SIDE } else { SIDE + 0.5 };
        let at = |tile: i64, origin: i64| ((tile - origin) as f64 * SIDE).to_string();
        let props = [
            val("class", "absolute"),
            val("left", at(tile.x, origin.0)),
            val("top", at(tile.y, origin.1)),
            val("width", side.to_string()),
            val("height", side.to_string()),
            image.prop("background-image"),
        ];
        page.put("view", &self.view(tile), &props);
    }

    fn has(&self, tile: Tile) -> bool {
        let held = self.images.get(&tile.wrapped());
        // Without buildings, there is no reason to show those of another level.
        held.is_some_and(|h| h.image.is_some() || self.part == Part::Houses)
    }

    fn has_picture(&self, tile: Tile) -> bool {
        let held = self.images.get(&tile.wrapped());
        held.is_some_and(|h| h.image.is_some())
    }

    fn draw(&mut self, visible: &[Tile], camera: &Camera, size: At, page: &mut Page) {
        self.time += 1;
        let mut shown = tiles::shown(visible, |t| self.has(t));
        shown.retain(|t| self.has_picture(*t));
        for tile in visible.iter().chain(&shown) {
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
    }

    fn draw_level(
        &mut self,
        z: u8,
        wanted: BTreeSet<Tile>,
        camera: &Camera,
        size: At,
        page: &mut Page,
    ) {
        let level = self.levels.remove(&z).unwrap_or_default();
        for gone in level.tiles.difference(&wanted) {
            page.remove("view", &self.view(*gone));
        }
        if wanted.is_empty() {
            return;
        }
        let id = self.level_view(z);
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
            page.patch_with("view", &id, |page| {
                for tile in new {
                    self.put_tile(tile, origin, is_exact, page);
                }
            });
        }
        let level = Level {
            origin,
            is_exact,
            placed,
            tiles: wanted,
        };
        self.levels.insert(z, level);
    }
}

impl Default for Canvas {
    fn default() -> Self {
        Self::new(Ids::default())
    }
}

impl Canvas {
    pub fn new(ids: Ids) -> Self {
        Self {
            ground: Sheet::new(ids.clone(), Part::Ground),
            houses: Sheet::new(ids.clone(), Part::Houses),
            ids,
            kept: KEPT,
            has_houses: false,
            is_flat_hidden: false,
            line: Vec::new(),
            drawn: None,
            pieces: Vec::new(),
        }
    }

    /// The views that all of it is in, with all that it shows now. `skyline` draws houses with walls, which are between.
    pub fn window(&self, skyline: &Skyline, page: &mut Page) {
        let props = [val("class", "absolute left-0 top-0 w-0 h-0")];
        self.ground.window(page);
        let mut flat = props.to_vec();
        flat.extend(self.is_flat_hidden.then(|| flag("hidden")));
        page.put_with("view", &self.ids.of("flat"), &flat, |page| {
            self.houses.window(page);
        });
        skyline.window(page);
        let mut route = props.to_vec();
        let drawn = self.drawn.as_ref().filter(|_| !self.pieces.is_empty());
        route.extend(
            drawn
                .into_iter()
                .flat_map(|d| place(d.placed.0, d.placed.1)),
        );
        page.put_with("view", &self.ids.of("route"), &route, |page| {
            for (i, piece) in self.pieces.iter().enumerate() {
                draw_piece(&self.piece(i), piece, page);
            }
        });
    }

    fn piece(&self, i: usize) -> String {
        self.ids.of(&format!("piece{i}"))
    }

    /// What it may take in memory, from 0 to 1, as there can be other maps
    pub fn use_share(&mut self, share: f64) {
        self.kept = (KEPT as f64 * share) as usize;
    }

    /// A picture has come, with how large it is in memory. Returns the one that it replaces, for when nothing shows
    /// it any more.
    pub fn put(&mut self, tile: Tile, part: Part, image: Option<(Image, usize)>) -> Option<Image> {
        let sheet = match part {
            Part::Ground => &mut self.ground,
            Part::Houses | Part::Walls => &mut self.houses,
        };
        let used = sheet.time;
        sheet.changed.insert(tile);
        let (image, size) = image.unzip();
        let size = size.unwrap_or(0);
        sheet.images.insert(tile, Held { image, size, used })?.image
    }

    pub fn show_houses(&mut self, has_houses: bool) {
        self.has_houses = has_houses;
    }

    /// Whether something else shows all of them
    pub fn hide_flat(&mut self, is_hidden: bool, page: &mut Page) {
        if self.is_flat_hidden != is_hidden {
            self.is_flat_hidden = is_hidden;
            let hidden = match is_hidden {
                true => flag("hidden"),
                false => Prop::remove("hidden"),
            };
            page.patch("view", &self.ids.of("flat"), &[hidden]);
        }
    }

    /// All pictures are for something else now.
    pub fn clear(&mut self) -> Vec<Image> {
        let sheets = [&mut self.ground, &mut self.houses].into_iter();
        let all = sheets.flat_map(|s| std::mem::take(&mut s.images));
        all.filter_map(|(_, held)| held.image).collect()
    }

    /// They have other colors soon. Until then, those that can be seen stay.
    pub fn clear_unseen(&mut self) -> Vec<Image> {
        let sheets = [&mut self.ground, &mut self.houses].into_iter();
        let gone = sheets.flat_map(|s| {
            let time = s.time;
            s.images.extract_if(move |_, held| held.used < time)
        });
        gone.filter_map(|(_, held)| held.image).collect()
    }

    pub fn set_line(&mut self, line: Vec<Point>) {
        self.line = line;
        self.drawn = None;
    }

    pub fn draw(&mut self, camera: &Camera, size: At, most: u8, page: &mut Page) {
        let visible = tiles::visible(camera, size, tiles::level(camera.zoom, most));
        self.ground.draw(&visible, camera, size, page);
        let visible = if self.has_houses { &visible[..] } else { &[] };
        self.houses.draw(visible, camera, size, page);
        self.draw_route(camera, size, page);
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
            for i in pieces.len()..self.pieces.len() {
                page.remove("view", &self.piece(i));
            }
            self.pieces = pieces;
            self.drawn = Some(Drawn {
                camera: *camera,
                size,
                placed: (1.0, (0.0, 0.0)),
            });
            if !self.pieces.is_empty() {
                page.patch_with("view", &self.ids.of("route"), |page| {
                    for (i, piece) in self.pieces.iter().enumerate() {
                        draw_piece(&self.piece(i), piece, page);
                    }
                });
            }
        }
        if let Some(drawn) = self.drawn.as_mut().filter(|_| !self.pieces.is_empty()) {
            let (scale, at) = moved(drawn);
            drawn.placed = (scale, at);
            page.patch("view", &self.ids.of("route"), &place(scale, at));
        }
    }

    /// Those that haven't been seen for the longest time, if they take too much memory
    pub fn forget(&mut self) -> Vec<(Tile, Part, Option<Image>)> {
        let sheets = [&self.ground, &self.houses];
        let sizes = sheets.iter().flat_map(|s| s.images.values());
        let mut size: usize = sizes.map(|held| held.size + SMALL).sum();
        if size <= self.kept {
            return Vec::new();
        }
        let mut old = Vec::new();
        for sheet in sheets {
            let unseen = sheet.images.iter().filter(|(_, h)| h.used < sheet.time);
            let ages = unseen.map(|(tile, h)| (sheet.time - h.used, *tile, sheet.part, h.size));
            old.extend(ages);
        }
        old.sort_by_key(|(age, tile, ..)| (Reverse(*age), *tile));
        let mut gone = Vec::new();
        for (_, tile, part, bytes) in old {
            // Some more, so that this isn't needed for each new one
            if size <= self.kept / 4 * 3 {
                break;
            }
            size -= bytes + SMALL;
            let sheet = match part {
                Part::Ground => &mut self.ground,
                Part::Houses | Part::Walls => &mut self.houses,
            };
            let image = sheet.images.remove(&tile).and_then(|h| h.image);
            gone.push((tile, part, image));
        }
        gone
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
            let tile = Tile { z, x, y };
            self.canvas
                .put(tile, Part::Ground, Some((image, 256 << 10)))
        }

        fn draw(&mut self, x: f64, y: f64, zoom: f64) -> String {
            let mut page = Page::new(());
            let camera = Camera {
                x,
                y,
                zoom,
                ..Camera::default()
            };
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
                ..Camera::default()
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
        for x in 0..600 {
            t.put(10, x, 100);
        }
        assert!(t.canvas.forget().is_empty());
        for x in 600..640 {
            t.put(10, x, 100);
        }
        t.put(2, 1, 1);
        t.draw(0.5, 0.375, 2.0);
        let gone = t.canvas.forget();
        assert!(gone.len() > 50 && gone.iter().all(|(t, ..)| t.z == 10));
        assert!(t.canvas.ground.has(Tile { z: 2, x: 1, y: 1 }));
        assert_eq!(t.canvas.clear().len(), 641 - gone.len());
    }

    #[test]
    fn buildings_are_in_front() {
        let mut t = Test::new();
        let mut page = Page::new(());
        t.canvas.window(&Skyline::default(), &mut page);
        page.send(&t.out);
        let out = (t.take)();
        assert!(
            out.find("+view level22") < out.find("+view houses0"),
            "{out}"
        );
        assert!(
            out.find("+view houses22") < out.find("+view skyline"),
            "{out}"
        );
        assert!(out.find("+view skyline") < out.find("+view route"), "{out}");

        let picture = Picture {
            width: 1,
            height: 1,
            rgba: vec![0; 4],
        };
        let image = t.out.lock().upload(&picture);
        (t.take)();
        let tile = Tile { z: 2, x: 1, y: 1 };
        t.canvas.put(tile, Part::Houses, Some((image, 4)));
        assert!(!t.draw(0.5, 0.375, 2.0).contains("+view h2_1_1"));
        t.canvas.show_houses(true);
        assert!(t.draw(0.5, 0.375, 2.0).contains("+view h2_1_1"));
        // One level up, there are none, which is different from not knowing that.
        assert!(!t.draw(0.45, 0.375, 1.0).contains("-view h2_1_1"));
        for (x, y) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            t.canvas.put(Tile { z: 1, x, y }, Part::Houses, None);
        }
        assert!(t.draw(0.45, 0.375, 1.0).contains("-view h2_1_1"));
        t.canvas.show_houses(false);
        assert_eq!(t.draw(0.45, 0.375, 1.0), "");
    }

    #[test]
    fn flat_ones_give_way() {
        let (out, take) = test_out();
        let mut canvas = Canvas::default();
        let mut hide = |is_hidden| {
            let mut page = Page::new(());
            canvas.hide_flat(is_hidden, &mut page);
            page.send(&out);
            take()
        };
        assert_eq!(hide(false), "");
        assert!(hide(true).contains("@view flat hidden"));
        assert_eq!(hide(true), "");
        assert!(hide(false).contains("@view flat ~hidden"));
    }

    #[test]
    fn other_colors() {
        let mut t = Test::new();
        t.put(2, 1, 1);
        t.put(9, 1, 1);
        t.draw(0.5, 0.375, 2.0);
        assert_eq!(t.canvas.clear_unseen().len(), 1);
        assert!(t.canvas.ground.has(Tile { z: 2, x: 1, y: 1 }));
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
