//! What something is made of: clay, parchment, leather and so on, with an outline that can be cut, stepped or crooked. This
//! is the same calculation as in the compositor's shader `matter.wgsl`, so a change there belongs here, too.
//!
//! The grain is a tile that is calculated once, and that the shader gets as a texture. So both look the same, and what is
//! large costs no more than a picture does.

use std::f32::consts::FRAC_1_SQRT_2;
use std::ops::Range;
use std::sync::OnceLock;

use glam::{Vec2, Vec3, Vec4, vec2, vec3};

use crate::color::{from_srgb, to_srgb};
use crate::shape::{RoundBox, Shade, smoothstep};

/// How many pixels a tile has at each side, and how many logical ones these are
pub const TILE: usize = 1024;
pub const TILE_SIZE: f32 = 512.0;

/// So many lines can be around it.
pub const MOST_RINGS: usize = 8;

/// So many colors can follow each other from one end to the other.
pub const MOST_STOPS: usize = 6;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Grain {
    #[default]
    Plain,
    Clay,
    /// Clay that someone has written on, with wedges between ruled lines
    Tablet,
    Parchment,
    Leather,
    Stone,
    Metal,
    Wood,
}

/// The outline at the corners, which are as large as those of the view
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Outline {
    #[default]
    Round,
    /// Straight, across the corner
    Cut,
    /// Round, but of large pixels
    Steps,
    /// As if made by hand
    Rough,
    /// A lump of something that someone has pressed flat: the sides bulge, and pieces are missing at the edge. It takes
    /// up to [`SLAB`] logical pixels of its box for that.
    Slab,
}

/// As far as the edge of a [`Outline::Slab`] can be from its box, in logical pixels
pub const SLAB: f32 = 31.0;

impl Grain {
    pub const ALL: [Self; 8] = [
        Self::Plain,
        Self::Clay,
        Self::Tablet,
        Self::Parchment,
        Self::Leather,
        Self::Stone,
        Self::Metal,
        Self::Wood,
    ];

    /// For each pixel how much it leans to the right and down, how bright it is, and how crooked an outline is there. 128 is
    /// nothing of it. It goes on at the other side without a seam.
    pub fn tile(self) -> &'static [[u8; 4]] {
        static TILES: [OnceLock<Vec<[u8; 4]>>; 8] = [const { OnceLock::new() }; 8];
        TILES[self as usize].get_or_init(|| make_tile(self))
    }

    /// How much of the lamp one sees in it
    pub fn gloss(self) -> f32 {
        match self {
            Self::Plain => 0.16,
            Self::Clay | Self::Tablet | Self::Parchment => 0.0,
            Self::Leather => 0.12,
            Self::Stone => 0.03,
            Self::Metal => 0.3,
            Self::Wood => 0.1,
        }
    }

    /// Whether what is dark is also warmer, as earth, skin and wood are
    pub fn is_warm(self) -> bool {
        !matches!(self, Self::Plain | Self::Metal | Self::Stone)
    }

    /// How high it is, and how bright. `p` is from 0 to 1 in the tile.
    fn look(self, p: Vec2) -> (f32, f32) {
        match self {
            Self::Plain => (0.0, 0.0),
            Self::Clay => clay(p),
            Self::Tablet => {
                let (height, tone) = clay(p);
                let deep = written(p);
                (height * 0.8 - deep * 9.0, tone - deep.min(0.5) * 0.3)
            }
            Self::Parchment => {
                let fibre = fbm(p, 40, 190, 2, 11) * 0.35 + fbm(p, 190, 50, 2, 12) * 0.25;
                let stain = fbm(p, 5, 5, 5, 13);
                let spot = smoothstep(0.35, 0.6, fbm(p, 14, 14, 3, 14));
                (
                    fibre + fbm(p, 12, 12, 3, 15) * 1.6,
                    stain * 0.55 + fibre * 0.3 - spot * 0.18,
                )
            }
            Self::Leather => {
                let bent = p + vec2(fbm(p, 20, 20, 2, 21), fbm(p, 20, 20, 2, 22)) * 0.006;
                let (near, next, cell) = cells(bent, 150, 23);
                let pebble = smoothstep(0.0, 0.4, next - near);
                let wear = fbm(p, 7, 7, 4, 24);
                (
                    pebble * 0.6 + wear,
                    pebble * 0.2 - 0.14 + wear * 0.35 + (cell - 0.5) * 0.08,
                )
            }
            Self::Stone => {
                let rough = fbm(p, 22, 22, 5, 31) * 3.2;
                let speck = fbm(p, 256, 256, 1, 32);
                (
                    rough + speck * 0.5,
                    fbm(p, 8, 8, 4, 33) * 0.4 + speck * 0.35,
                )
            }
            Self::Metal => {
                // Scratches from brushing, which are long and next to each other
                let brushed = fbm(p, 6, 512, 1, 41) * 0.6 + fbm(p, 14, 340, 1, 42) * 0.5;
                (brushed * 0.25, brushed * 0.3 + fbm(p, 2, 24, 2, 43) * 0.08)
            }
            Self::Wood => {
                // Cut along the trunk: rings that are bent, with fine pores
                let bend = fbm(p, 2, 9, 3, 51) * 1.1 + fbm(p, 5, 30, 2, 52) * 0.12;
                let ring = ((p.y * 26.0 + bend * 5.0) * std::f32::consts::TAU).sin();
                let ring = (ring * 0.5 + 0.5).powf(2.2);
                let pore = smoothstep(0.1, 0.5, fbm(p, 14, 420, 1, 53));
                let tone = fbm(p, 3, 14, 3, 54) * 0.35;
                (-ring * 0.25 - pore * 0.4, tone - ring * 0.32 - pore * 0.2)
            }
        }
    }
}

fn clay(p: Vec2) -> (f32, f32) {
    // Dents of fingers, and grit
    let lumps = fbm(p, 9, 9, 2, 1) * 2.7 + fbm(p, 40, 40, 2, 2) * 0.5;
    let fine = fbm(p, 200, 200, 2, 3) * 0.34;
    // Small holes where there was sand or straw, and a few cracks from drying
    let (near, _, cell) = cells(p, 44, 4);
    let hole = (1.0 - smoothstep(0.06, 0.22, near)) * f32::from(cell > 0.92);
    let torn = fbm(p, 90, 90, 2, 9) * 0.02;
    let crack = 1.0 - smoothstep(0.0, 0.011, (fbm(p, 5, 5, 4, 5) + torn).abs());
    let crack = crack * smoothstep(0.2, 0.4, fbm(p, 4, 4, 2, 6));
    // Salt and smoke
    let stain =
        smoothstep(0.05, 0.5, fbm(p, 7, 7, 5, 7)) - smoothstep(0.1, 0.5, fbm(p, 5, 5, 5, 10));
    let tone = stain * 0.32 + fbm(p, 130, 130, 2, 8) * 0.26;
    (
        lumps + fine - hole * 2.2 - crack * 2.4,
        tone - hole * 0.1 - crack * 0.25,
    )
}

/// How deep the wedges are that are pressed in there, from 0 to 1. They only look like writing.
fn written(p: Vec2) -> f32 {
    const ROWS: i32 = 20;
    const SIGNS: i32 = 22;
    let at = p * vec2(SIGNS as f32, ROWS as f32);
    let (column, row) = (at.x.floor() as i32, at.y.floor() as i32);
    // Ruled with a string
    let bent = (at.y + noise(p, 6, ROWS, 61) * 0.05).rem_euclid(1.0);
    let line = (1.0 - smoothstep(0.0, 0.035, bent.min(1.0 - bent))) * 0.16;
    let mut deep = line;
    for column in column - 1..=column + 1 {
        let (x, y) = (column.rem_euclid(SIGNS), row.rem_euclid(ROWS));
        let number = |i: i32| random(x * 31 + i, y, 62);
        // A space between words
        if number(0) < 0.1 {
            continue;
        }
        let corner = vec2(column as f32, row as f32);
        for i in 0..3 + (number(1) * 4.0) as i32 {
            let chance = |k: i32| number(8 * i + k + 2);
            let start = vec2(0.08 + chance(0) * 0.62, 0.14 + chance(1) * 0.5);
            let (along, wide) = match (chance(2) * 10.0) as i32 {
                0..=4 => (
                    vec2((chance(3) - 0.5) * 0.06, 0.28 + chance(4) * 0.2),
                    0.115,
                ),
                5..=7 => (vec2(0.3 + chance(4) * 0.3, (chance(3) - 0.5) * 0.06), 0.1),
                _ => (vec2(0.2, 0.17), 0.14),
            };
            let from = at - corner - start;
            let length = along.length();
            let t = from.dot(along) / (length * length);
            if !(-0.05..1.0).contains(&t) {
                continue;
            }
            // The corner of the reed goes in at the head, and comes out along the tail.
            let side = from.perp_dot(along) / length;
            let open = wide * (1.0 - t.max(0.0)).powi(2) + 0.022 * (1.0 - t);
            let head = smoothstep(-0.05, 0.03, t);
            let here = (1.0 - side.abs() / open).max(0.0) * open / wide * head;
            deep = deep.max(here.min(1.0));
        }
    }
    deep
}

fn hash(x: i32, y: i32, seed: u32) -> u32 {
    let mut h = (x as u32).wrapping_mul(0x9E37_79B1) ^ (y as u32).wrapping_mul(0x85EB_CA77);
    h = (h ^ seed.wrapping_mul(0xC2B2_AE3D)).wrapping_mul(0x27D4_EB2F);
    h ^= h >> 15;
    h = h.wrapping_mul(0x1656_67B1);
    h ^ (h >> 13)
}

fn random(x: i32, y: i32, seed: u32) -> f32 {
    (hash(x, y, seed) & 0xFFFF) as f32 / 65535.0
}

/// From -1 to 1, in so many cells across and down, and the same again after that
fn noise(p: Vec2, across: i32, down: i32, seed: u32) -> f32 {
    let p = p * vec2(across as f32, down as f32);
    let cell = p.floor();
    let t = p - cell;
    let t = t * t * (3.0 - 2.0 * t);
    let (x, y) = (cell.x as i32, cell.y as i32);
    let at = |dx: i32, dy: i32| {
        random((x + dx).rem_euclid(across), (y + dy).rem_euclid(down), seed) * 2.0 - 1.0
    };
    let top = at(0, 0) + (at(1, 0) - at(0, 0)) * t.x;
    let bottom = at(0, 1) + (at(1, 1) - at(0, 1)) * t.x;
    top + (bottom - top) * t.y
}

/// Several of these, each finer and fainter than the one before
fn fbm(p: Vec2, across: i32, down: i32, count: u32, seed: u32) -> f32 {
    let (mut sum, mut all, mut part) = (0.0, 0.0, 1.0);
    for i in 0..count {
        sum += part * noise(p, across << i, down << i, seed.wrapping_add(i * 101));
        all += part;
        part *= 0.5;
    }
    sum / all
}

/// How far the nearest and the next of the points are that are spread in `count` cells, and a number for the nearest
fn cells(p: Vec2, count: i32, seed: u32) -> (f32, f32, f32) {
    let p = p * count as f32;
    let cell = p.floor();
    let (mut near, mut next, mut id) = (9.0_f32, 9.0_f32, 0.0);
    for dy in -1..=1 {
        for dx in -1..=1 {
            let (x, y) = (cell.x as i32 + dx, cell.y as i32 + dy);
            let (wx, wy) = (x.rem_euclid(count), y.rem_euclid(count));
            let at = vec2(random(wx, wy, seed), random(wx, wy, seed + 1));
            let away = (vec2(x as f32, y as f32) + at - p).length();
            if away < near {
                (next, near, id) = (near, away, random(wx, wy, seed + 2));
            } else {
                next = next.min(away);
            }
        }
    }
    (near, next, id)
}

fn make_tile(grain: Grain) -> Vec<[u8; 4]> {
    let place = |x: usize, y: usize| vec2(x as f32, y as f32) / TILE as f32;
    let row =
        |y: usize| -> Vec<(f32, f32)> { (0..TILE).map(|x| grain.look(place(x, y))).collect() };
    // Each row takes a few dozen microseconds, so a few threads are worth it.
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(8));
    let part = TILE.div_ceil(threads);
    let looks: Vec<(f32, f32)> = std::thread::scope(|scope| {
        let parts = (0..threads).map(|i| {
            let rows = (i * part).min(TILE)..((i + 1) * part).min(TILE);
            scope.spawn(move || rows.flat_map(row).collect::<Vec<_>>())
        });
        let parts: Vec<_> = parts.collect();
        let all = parts.into_iter().flat_map(|p| p.join().unwrap_or_default());
        all.collect()
    });
    let byte = |v: f32| (v.clamp(-1.0, 1.0) * 127.0 + 128.0).round() as u8;
    let high = |x: usize, y: usize| looks.get(y % TILE * TILE + x % TILE).map_or(0.0, |l| l.0);
    // What is between a place and the lamp, and how much of the sky it sees
    let hidden = |x: usize, y: usize| {
        let here = high(x, y);
        let (mut shadow, mut closed) = (0.0_f32, 0.0_f32);
        for step in [1_usize, 2, 3, 5, 8, 12] {
            let far = step as f32;
            let lamp = high(
                x + TILE - (step * 3).div_ceil(5),
                y + TILE - (step * 4).div_ceil(5),
            );
            shadow = shadow.max((lamp - here - far * 0.55) / (0.5 + far * 0.2));
            if step < 8 {
                let around = high(x + step, y) + high(x, y + step) + high(x + TILE - step, y);
                let around = (around + high(x, y + TILE - step)) * 0.25;
                closed = closed.max((around - here) / (far + 1.0));
            }
        }
        shadow.clamp(0.0, 1.0) * 0.6 + closed.clamp(0.0, 1.0) * 0.55
    };
    let has_shadows = !matches!(grain, Grain::Plain | Grain::Metal | Grain::Parchment);
    let tones = (0..TILE * TILE).map(|i| {
        let tone = looks.get(i).map_or(0.0, |l| l.1);
        if has_shadows {
            tone - hidden(i % TILE, i / TILE)
        } else {
            tone
        }
    });
    let tones: Vec<f32> = tones.collect();
    let leans = (0..TILE * TILE).map(|i| {
        let (x, y) = (i % TILE, i / TILE);
        let lean = vec2(
            high(x + 1, y) - high(x + TILE - 1, y),
            high(x, y + 1) - high(x, y + TILE - 1),
        );
        lean.clamp(Vec2::NEG_ONE, Vec2::ONE)
    });
    let leans: Vec<Vec2> = leans.collect();
    // As a whole, it has the color that someone has said, and is level, also if what is steep has been cut off.
    let mean = tones.iter().sum::<f32>() / tones.len() as f32;
    let slope = leans.iter().sum::<Vec2>() / leans.len() as f32;
    let all = tones
        .iter()
        .zip(leans)
        .enumerate()
        .map(|(i, (tone, lean))| {
            let (x, y) = (i % TILE, i / TILE);
            let lean = lean - slope;
            let p = place(x, y);
            let crooked = fbm(p, 11, 11, 2, 91) * 0.75 + fbm(p, 60, 60, 2, 92) * 0.25;
            [byte(lean.x), byte(lean.y), byte(tone - mean), byte(crooked)]
        });
    all.collect()
}

/// A view that is made of something
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Matter {
    pub shape: RoundBox,
    pub grain: Grain,
    pub outline: Outline,
    /// How far it is raised, or pressed in if negative, in pixels
    pub height: f32,
    /// How much one sees of the grain
    pub strength: f32,
    /// How wide a line is, and how large pixels of [`Outline::Steps`] are
    pub unit: f32,
    /// Pixels for each logical one
    pub scale: f32,
    /// Where in the tile it begins, in logical pixels
    pub start: Vec2,
    /// At the top and the bottom, in sRGB
    pub fill: [Vec4; 2],
    /// From the outside in: of the top and left, and of the bottom and right, in sRGB
    pub rings: Vec<(Vec4, Vec4)>,
    /// From the left to the right, or down if it is a lot higher than wide, in sRGB
    pub ramp: Vec<Vec4>,
    /// A bit for each ring that has the colors of the ramp instead, and [`RAMP_FILL`] if all of it has
    pub ramped: u32,
    /// How bright the lines are. More than 1 is brighter than white can be, as for a lamp, so they bloom.
    pub power: f32,
}

pub const RAMP_FILL: u32 = 1 << 8;

/// Where the light comes from
const LAMP: Vec3 = vec3(-0.45, -0.60, 0.66);

/// Between that and who looks at it
const HALF: Vec3 = vec3(-0.247, -0.329, 0.911);

impl Matter {
    fn sample(&self, p: Vec2) -> Vec4 {
        let tile = self.grain.tile();
        let p = (p / self.scale.max(0.01) + self.start) * (TILE as f32 / TILE_SIZE) - 0.5;
        let cell = p.floor();
        let t = p - cell;
        let (x, y) = (cell.x as i32, cell.y as i32);
        let most = TILE as i32;
        let at = |dx: i32, dy: i32| {
            let i = (y + dy).rem_euclid(most) * most + (x + dx).rem_euclid(most);
            let texel = tile.get(i as usize).copied().unwrap_or([128; 4]);
            Vec4::from(texel.map(f32::from))
        };
        let top = at(0, 0).lerp(at(1, 0), t.x);
        let all = top.lerp(at(0, 1).lerp(at(1, 1), t.x), t.y);
        (all - 128.0) / 127.0
    }

    /// How far a point is from the outline, more than 0 inside of it
    fn depth(&self, p: Vec2, crooked: f32) -> f32 {
        let size = self.shape.size();
        let half = size * 0.5;
        let c = &self.shape.corners.0;
        let radius = match (p.y > half.y, p.x > half.x) {
            (false, false) => c[0].x,
            (false, true) => c[1].x,
            (true, true) => c[2].x,
            (true, false) => c[3].x,
        };
        let radius = radius.min(half.min_element());
        let mut near = p.min(size - p);
        let mut missing = 0.0;
        if self.outline == Outline::Slab {
            // What is pressed in has less room for that, and isn't the same each time.
            let (most, other) = match self.height < 0.0 {
                true => (
                    0.45,
                    (size.y / (48.0 * self.scale)).floor() * 37.0 * self.scale,
                ),
                false => (1.0, 0.0),
            };
            let much = (size.min_element() / (360.0 * self.scale)).clamp(0.2, most) * self.scale;
            if near.min_element() > 3.0 * SLAB * much {
                return near.min_element() - SLAB * much;
            }
            let side = p / size.max(Vec2::ONE) * 2.0 - 1.0;
            near -= vec2(side.y * side.y, side.x * side.x) * 10.0 * much;
            let lump = self.sample(p / 5.0 + other).w;
            let chip = smoothstep(
                0.2,
                0.42,
                self.sample(p / 2.5 + 97.0 * self.scale + other).w,
            );
            missing = (5.0 + 6.0 * lump + 9.0 * chip) * much + 1.0 * crooked * self.scale;
        }
        if self.outline == Outline::Steps {
            near = ((near / self.unit).floor() + 0.5) * self.unit;
        }
        let corner = radius - near;
        let mut depth = near.min_element();
        if corner.min_element() > 0.0 {
            depth = match self.outline {
                Outline::Cut => depth.min((radius - corner.x - corner.y) * FRAC_1_SQRT_2),
                _ => radius - corner.length(),
            };
        }
        match self.outline {
            Outline::Steps => ((depth / self.unit).floor() + 0.5) * self.unit,
            Outline::Rough => depth - (1.3 + 1.7 * crooked) * self.scale,
            Outline::Slab => depth - missing,
            _ => depth,
        }
    }

    /// How high the edge is, which is round
    fn rise(&self, depth: f32) -> f32 {
        let high = self.height.abs();
        let wide = 1.8 * high;
        if high <= 0.0 || depth >= wide {
            return high * self.height.signum();
        }
        let t = 1.0 - (depth / wide).clamp(0.0, 1.0);
        high * (1.0 - t * t).sqrt() * self.height.signum()
    }

    /// How much light gets there: the walls around what is pressed in are in the way, and where something raised
    /// touches what it is on, it is darker.
    fn shadow(&self, p: Vec2, depth: f32, crooked: f32) -> f32 {
        let high = self.height.abs();
        if high <= 0.0 || depth > 3.5 * high {
            return 1.0;
        }
        if self.height > 0.0 {
            return 0.72 + 0.28 * smoothstep(0.0, 0.9 * high, depth);
        }
        let toward = self.depth(p + vec2(-0.6, -0.8) * 1.7 * high, crooked);
        let wall = smoothstep(-0.9 * high, 1.1 * high, toward);
        (0.5 + 0.5 * wall) * (0.8 + 0.2 * smoothstep(0.0, 2.5 * high, depth))
    }

    fn is_flat(&self) -> bool {
        let is_crooked = matches!(self.outline, Outline::Rough | Outline::Slab);
        self.grain == Grain::Plain && !is_crooked && self.height == 0.0
    }

    /// The color of the ramp at a place
    fn along(&self, p: Vec2) -> Vec4 {
        let size = self.shape.size().max(Vec2::ONE);
        let t = if size.y > 2.0 * size.x {
            p.y / size.y
        } else {
            p.x / size.x
        };
        let t = t.clamp(0.0, 1.0) * self.ramp.len().saturating_sub(1) as f32;
        let at = |i: usize| self.ramp.get(i).or(self.ramp.last()).copied();
        let (from, to) = (at(t as usize), at(t as usize + 1));
        from.unwrap_or_default()
            .lerp(to.unwrap_or_default(), t.fract())
    }
}

impl Shade for Matter {
    fn at(&self, p: Vec2) -> Vec4 {
        let size = self.shape.size();
        let p = p - self.shape.min;
        let grain = match self.is_flat() {
            true => Vec4::ZERO,
            false => self.sample(p),
        };
        let depth = self.depth(p, grain.w);
        let share = (depth + 0.5).clamp(0.0, 1.0);
        if share <= 0.0 {
            return Vec4::ZERO;
        }
        let y = match self.outline {
            Outline::Steps => (p.y / self.unit).floor() * self.unit,
            _ => p.y,
        };
        let mut color = self.fill[0].lerp(self.fill[1], (y / size.y.max(1.0)).clamp(0.0, 1.0));
        let ramp = match self.ramped {
            0 => Vec4::ZERO,
            _ => self.along(p),
        };
        if self.ramped & RAMP_FILL != 0 {
            color = ramp;
        }
        // Where two sides meet, each has its half.
        let lit = (size - p).min_element() - p.min_element();
        let lit = (lit * FRAC_1_SQRT_2 + 0.5).clamp(0.0, 1.0);
        let mut power = 1.0;
        for (i, (bright, dark)) in self.rings.iter().enumerate() {
            let inside = depth - i as f32 * self.unit + 0.5;
            let part = inside.clamp(0.0, 1.0) - (inside - self.unit).clamp(0.0, 1.0);
            if part > 0.0 {
                let line = match self.ramped & (1 << i) {
                    0 => dark.lerp(*bright, lit),
                    _ => ramp,
                };
                color = color.lerp(line, part);
                power += (self.power.max(1.0) - power) * part;
            }
        }
        let mut light = color.truncate().map(from_srgb) * power;
        if !self.is_flat() {
            let dark = grain.z * self.strength;
            light *= match self.grain.is_warm() {
                true => vec3(dark * 0.72, dark * 0.95, dark * 1.2).map(f32::exp),
                false => Vec3::splat((dark * 0.9).exp()),
            };
            let mut lean = vec2(grain.x, grain.y) * self.strength * 2.2;
            if self.height != 0.0 && depth < 1.8 * self.height.abs() + 1.0 {
                let high = |by: Vec2| self.rise(self.depth(p + by, grain.w));
                lean += vec2(
                    high(vec2(0.5, 0.0)) - high(vec2(-0.5, 0.0)),
                    high(vec2(0.0, 0.5)) - high(vec2(0.0, -0.5)),
                ) * 0.8;
            }
            let normal = vec3(-lean.x, -lean.y, 1.0).normalize();
            let shine = (normal.dot(LAMP) / LAMP.z).clamp(0.12, 1.9);
            light *= shine * self.shadow(p, depth, grain.w);
            light += Vec3::splat(self.grain.gloss() * normal.dot(HALF).max(0.0).powi(40)) * color.w;
            // What is bright gets a bit of the color of the lamp, as a surface that isn't quite dull.
            light += Vec3::splat(0.05) * (shine - 1.15).max(0.0) * color.w;
            if self.grain == Grain::Parchment {
                // Old pages are darker at the edge.
                let burnt = (-(depth.max(0.0)) / (16.0 * self.scale)).exp() * self.strength;
                light *= Vec3::ONE - vec3(0.25, 0.38, 0.52) * burnt.min(1.0);
            }
        }
        (light * color.w).extend(color.w) * share
    }

    fn same_along(&self, y: f32) -> Range<f32> {
        if !self.is_flat() || self.ramped != 0 {
            return 0.0..0.0;
        }
        let radii = self.shape.corners.0.iter();
        let radius = radii.fold(0.0_f32, |all, r| all.max(r.x));
        let y = (y - self.shape.min.y).min(self.shape.max.y - y);
        let lines = (self.rings.len() as f32 + 1.0) * self.unit;
        let sides = lines
            + if y < radius + lines {
                radius + lines
            } else {
                2.0
            };
        self.shape.min.x + sides..self.shape.max.x - sides
    }
}

impl Matter {
    /// With few colors, all would only be dots.
    pub fn plain(mut self) -> Self {
        (self.grain, self.strength, self.height) = (Grain::Plain, 0.0, 0.0);
        if matches!(self.outline, Outline::Rough | Outline::Slab) {
            self.outline = Outline::Round;
        }
        let [top, bottom] = self.fill;
        let middle = (top + bottom) * 0.5;
        let middle = middle
            .truncate()
            .map(from_srgb)
            .map(to_srgb)
            .extend(middle.w);
        self.fill = [middle; 2];
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shape::Corners;

    fn matter(outline: Outline) -> Matter {
        Matter {
            shape: RoundBox::new(vec2(60.0, 40.0), Corners::all(8.0)),
            outline,
            unit: 1.0,
            scale: 1.0,
            fill: [Vec4::ONE; 2],
            rings: vec![(Vec4::new(1.0, 0.0, 0.0, 1.0), Vec4::new(0.0, 0.0, 1.0, 1.0))],
            ..Matter::default()
        }
    }

    #[test]
    fn corners() {
        for outline in [Outline::Round, Outline::Cut, Outline::Steps] {
            let all = matter(outline);
            assert_eq!(all.at(vec2(0.5, 0.5)), Vec4::ZERO, "{outline:?}");
            assert_eq!(all.at(vec2(30.5, 20.5)), Vec4::ONE, "{outline:?}");
            // The line goes along the sides, with a color for two of them.
            assert_eq!(all.at(vec2(30.5, 0.5)), Vec4::new(1.0, 0.0, 0.0, 1.0));
            assert_eq!(all.at(vec2(30.5, 39.5)), Vec4::new(0.0, 0.0, 1.0, 1.0));
        }
    }

    #[test]
    fn ramps_go_from_one_end_to_the_other() {
        let (red, green) = (Vec4::new(1.0, 0.0, 0.0, 1.0), Vec4::new(0.0, 1.0, 0.0, 1.0));
        let mut all = matter(Outline::Cut);
        (all.ramp, all.ramped) = (vec![red, green, Vec4::W], 1);
        let of = |m: &Matter, x: f32, y: f32| m.at(vec2(x, y));
        assert!(of(&all, 9.5, 0.5).x > 0.4 && of(&all, 30.0, 0.5).abs_diff_eq(green, 1e-3));
        assert!(of(&all, 59.5, 20.0).truncate().length() < 0.01);
        assert_eq!(of(&all, 30.5, 20.5), Vec4::ONE);
        all.ramped = RAMP_FILL;
        assert!(of(&all, 30.0, 20.5).abs_diff_eq(green, 1e-3));
    }

    #[test]
    fn slabs_stay_in_their_box() {
        let all = Matter {
            shape: RoundBox::new(vec2(700.0, 500.0), Corners::all(20.0)),
            grain: Grain::Clay,
            rings: Vec::new(),
            ..matter(Outline::Slab)
        };
        let edge = |y: f32| (0..60).find(|x| all.at(vec2(*x as f32 + 0.5, y)).w > 0.5);
        let edges: Vec<_> = (0..40).map(|i| edge(60.0 + i as f32 * 9.0)).collect();
        // What is in it begins behind that, and there is always something there.
        assert!(edges.iter().all(|x| x.is_some_and(|x| x as f32 <= SLAB)));
        let (least, most) = (edges.iter().min().unwrap(), edges.iter().max().unwrap());
        assert!(most.unwrap() - least.unwrap() > 6, "{edges:?}");
    }

    #[test]
    fn steps_have_no_soft_pixels() {
        let all = Matter {
            unit: 2.0,
            ..matter(Outline::Steps)
        };
        for i in 0..60 * 40 {
            let color = all.at(vec2((i % 60) as f32 + 0.5, (i / 60) as f32 + 0.5));
            assert!(color.w == 0.0 || color.w == 1.0, "{i}: {color}");
        }
    }

    #[test]
    fn rows_are_the_same_where_they_say_so() {
        for outline in [Outline::Round, Outline::Cut, Outline::Steps] {
            let all = matter(outline);
            for y in 0..40 {
                let y = y as f32 + 0.5;
                let range = all.same_along(y);
                let first = all.at(vec2(range.start.ceil() + 0.5, y));
                let mut x = range.start.ceil() + 0.5;
                while x < range.end {
                    assert!(
                        all.at(vec2(x, y)).abs_diff_eq(first, 1e-4),
                        "{outline:?} {x} {y}"
                    );
                    x += 1.0;
                }
            }
        }
    }

    #[test]
    fn grains() {
        for grain in Grain::ALL {
            let tile = grain.tile();
            assert_eq!(tile.len(), TILE * TILE);
            let mean = |i: usize| {
                let sum: f64 = tile.iter().map(|t| f64::from(t[i]) - 128.0).sum();
                sum / tile.len() as f64
            };
            // None of them leans to one side as a whole, or changes a color much.
            assert!(mean(0).abs() < 2.0 && mean(1).abs() < 2.0, "{grain:?}");
            assert!(mean(2).abs() < 32.0, "{grain:?}: {}", mean(2));
        }
    }

    #[test]
    fn what_is_raised_is_lit_from_the_top_left() {
        let mut all = matter(Outline::Round);
        all.rings.clear();
        all.fill = [Vec4::new(0.5, 0.5, 0.5, 1.0); 2];
        all.height = 3.0;
        let of = |m: &Matter, y: f32| m.at(vec2(30.5, y)).x;
        assert!(of(&all, 1.5) > of(&all, 20.5) && of(&all, 38.5) < of(&all, 20.5));
        all.height = -3.0;
        assert!(of(&all, 1.5) < of(&all, 20.5) && of(&all, 38.5) > of(&all, 20.5));
    }
}
