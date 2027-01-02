//! Foil balloons of our three letters, drawn live. `assets/wallpapers/blender` blows them up with a simulation, and `export.py`
//! there writes them as a glTF file, which is read here.

use std::f32::consts::{PI, TAU};

use serde_json::Value;

use super::options::{SPEED, much, switch};
use super::{About, Ask, Group, Now, Saver};
use crate::draw::{Color, Sheet, mix, rows, scale, smooth};
use crate::noise::{Chance, soft};
use crate::solid::{Corner, Mesh, Place, V3, View, along, cross, dot, less, unit};

pub const ALL: &[About] = &[About {
    id: "foil-balloons",
    label: tr_later!("Foil Balloons"),
    group: Group::Fun,
    note: tr_later!("Our letters at a party. Somebody let go of the strings."),
    themes: &["cupertino-classic", "redmond-glass"],
    lines: 900,
    settings: &[
        SPEED,
        much("wind", tr_later!("weather", "Wind")),
        switch("strings", tr_later!("Strings"), true),
    ],
    make: |ask| Box::new(Balloons::new(ask)),
}];

/// Reads the parts of a glTF file that are in ours. There are only ours, so nothing else has to work.
/// Each comes with where its string begins.
fn read(data: &[u8]) -> Option<Vec<(Mesh, V3)>> {
    let number = |at: usize| Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?));
    let long = number(12)? as usize;
    let told: Value = serde_json::from_slice(data.get(20..20 + long)?).ok()?;
    let all = data.get(28 + long..)?;
    let of = |v: &Value| v.as_u64().map(|v| v as usize);
    // Where the numbers of something are, and how many there are
    let part = |which: &Value| {
        let found = &told["accessors"][of(which)?];
        let view = &told["bufferViews"][of(&found["bufferView"])?];
        let from = of(&view["byteOffset"])?;
        let bytes = all.get(from..from + of(&view["byteLength"])?)?;
        Some((bytes, of(&found["count"])?))
    };
    let mesh = |node: &Value| {
        let size = node["scale"][0].as_f64()? as f32 / 32767.0;
        let parts = &told["meshes"][of(&node["mesh"])?]["primitives"][0];
        let (points, count) = part(&parts["attributes"]["POSITION"])?;
        let (normals, _) = part(&parts["attributes"]["NORMAL"])?;
        let (light, _) = part(&parts["attributes"]["COLOR_0"])?;
        let (faces, _) = part(&parts["indices"])?;
        let corner = |i: usize| {
            let at = points.get(i * 8..i * 8 + 6)?;
            let normal = normals.get(i * 4..i * 4 + 3)?;
            Some(Corner {
                at: [0, 2, 4].map(|k| f32::from(i16::from_le_bytes([at[k], at[k + 1]])) * size),
                normal: [0, 1, 2].map(|k| f32::from(normal[k] as i8) / 127.0),
                // How much light gets there
                uv: [f32::from(*light.get(i * 4)?) / 255.0, 0.0],
            })
        };
        let short = |p: &[u8; 2]| u32::from(u16::from_le_bytes(*p));
        let faces = faces.as_chunks::<2>().0.as_chunks::<3>().0;
        let faces: Vec<_> = faces
            .iter()
            .map(|f| [0, 1, 2].map(|i| short(&f[i])))
            .collect();
        let is_right = faces.iter().flatten().all(|i| (*i as usize) < count);
        let corners = (0..count).map(corner).collect::<Option<_>>()?;
        let knot = &node["extras"]["knot"];
        let axis = |i: usize| knot[i].as_f64().map(|v| v as f32);
        let knot = [axis(0)?, axis(1)?, axis(2)?];
        is_right.then_some((Mesh { corners, faces }, knot))
    };
    told["nodes"].as_array()?.iter().map(mesh).collect()
}

/// Something bright with straight edges: the direction it is in, how wide and high it is, and its light
struct Lamp(V3, [f32; 2], Color);

const LAMPS: [Lamp; 9] = [
    // Two large soft boxes, and a narrow one
    Lamp([-0.80, 0.50, 0.55], [0.30, 0.42], [7.5, 7.0, 6.3]),
    Lamp([0.95, 0.20, 0.35], [0.10, 0.60], [5.0, 5.3, 6.0]),
    Lamp([0.20, 0.97, 0.10], [0.62, 0.16], [4.6, 4.4, 4.3]),
    Lamp([-0.95, -0.10, -0.30], [0.07, 0.75], [3.0, 2.6, 4.2]),
    // A window behind the audience, with four panes
    Lamp([0.24, 0.20, 1.00], [0.085, 0.13], [2.6, 2.9, 3.4]),
    Lamp([0.43, 0.20, 1.00], [0.085, 0.13], [2.6, 2.9, 3.4]),
    Lamp([0.24, 0.49, 1.00], [0.085, 0.13], [3.2, 3.5, 4.0]),
    Lamp([0.43, 0.49, 1.00], [0.085, 0.13], [3.2, 3.5, 4.0]),
    // A door that is open
    Lamp([-0.42, -0.06, 1.00], [0.07, 0.26], [2.6, 1.9, 1.1]),
];

/// What a room looks like in all directions, for what is reflected. It is an octahedron that was unfolded into a square, as it takes
/// little to find a place in it. What is behind the balloons is at its corners.
pub(super) struct Room(Vec<Color>);

const SIDE: usize = 896;

impl Room {
    pub fn new() -> Self {
        let mut all = vec![[0.0; 3]; SIDE * SIDE];
        rows(&mut all, SIDE, |j, row| {
            for (i, pixel) in row.iter_mut().enumerate() {
                let [x, y] = [i, j].map(|i| i as f32 / (SIDE - 1) as f32 * 2.0 - 1.0);
                let z = 1.0 - x.abs() - y.abs();
                let (x, y) = match z < 0.0 {
                    true => ((1.0 - y.abs()).copysign(x), (1.0 - x.abs()).copysign(y)),
                    false => (x, y),
                };
                *pixel = Self::light(unit([x, y, z]));
            }
        });
        Self(all)
    }

    /// What makes something look like metal is that the room is dark in most places, and very bright right beside them.
    fn light(way: V3) -> Color {
        let up = way[1];
        let things = soft(way[0] * 3.0 + 9.0, up * 4.0 + way[2] * 2.0, 5);
        // Dark walls, with a line where a lighter floor begins
        let wall = scale([0.085, 0.07, 0.12], 0.35 + 1.5 * things);
        let floor = {
            let far = (-0.13 / up.min(-0.05)).min(1.6);
            let boards = ((way[0] / up.min(-0.05)) * 2.2).fract().abs();
            let gap = smooth(0.0, 0.08, boards) * 0.5 + 0.5;
            scale(
                [0.95, 0.72, 0.50],
                (0.18 + 0.75 * far) * gap * (0.6 + 0.6 * things),
            )
        };
        let mut sum = mix(wall, floor, smooth(-0.14, -0.17, up));
        // People who look at them stand in front of it.
        let people = 0.02 + 0.30 * soft(way[0] * 7.0 + 40.0, 3.0, 2);
        if way[2] > 0.0 && up > -0.5 && up < people - 0.10 {
            sum = mix(
                sum,
                [0.025, 0.02, 0.035],
                smooth(0.2, 0.5, way[2]) * smooth(people - 0.10, people - 0.14, up),
            );
        }
        sum = mix(sum, [0.30, 0.31, 0.40], smooth(0.55, 1.0, up));
        for Lamp(at, [wide, high], light) in LAMPS {
            let at = unit(at);
            let side = unit(cross([0.0, 1.0, 0.001], at));
            let top = cross(at, side);
            let front = dot(way, at);
            if front <= 0.0 {
                continue;
            }
            let (x, y) = (dot(way, side) / front / wide, dot(way, top) / front / high);
            let inside = smooth(1.04, 0.96, x.abs()) * smooth(1.04, 0.96, y.abs());
            // Brightest in the middle, and it shines a bit on the wall around it
            let bulb = 1.0 - 0.55 * (x * x + y * y).min(1.0);
            let near = 0.03 / (0.8 + x * x + y * y);
            sum = along(sum, light, inside * bulb + near);
        }
        sum
    }

    pub fn seen(&self, [x, y, z]: V3) -> Color {
        let share = 1.0 / (x.abs() + y.abs() + z.abs());
        let (x, y) = (x * share, y * share);
        let (x, y) = match z < 0.0 {
            true => ((1.0 - y.abs()).copysign(x), (1.0 - x.abs()).copysign(y)),
            false => (x, y),
        };
        let [x, y] = [x, y].map(|v| (v * 0.5 + 0.5).clamp(0.0, 0.9999) * (SIDE - 1) as f32);
        let first = y as usize * SIDE + x as usize;
        let part = |i: usize| along(self.0[i], less(self.0[i + 1], self.0[i]), x.fract());
        let (a, b) = (part(first), part(first + SIDE));
        along(a, less(b, a), y.fract())
    }
}

/// What color light gets from the foil
const FOIL: [Color; 3] = [[0.01, 0.95, 0.04], [1.0, 0.035, 0.15], [1.0, 0.68, 0.03]];

/// From light to what screens show. Metal keeps its color where it is bright, and only lamps themselves get pale.
pub(super) struct Tone([f32; 1026]);

impl Tone {
    /// Square roots are close to what screens do with light, so few numbers are enough to get from one to the other.
    pub fn new() -> Self {
        Self(std::array::from_fn(|i| (i as f32 / 1024.0).powf(2.0 / 2.2)))
    }

    pub fn shown(&self, light: Color) -> Color {
        let most = light[0].max(light[1]).max(light[2]);
        // About 1 - e^-x
        let soft = |x: f32| 1.0 - 1.0 / (1.0 + x + 0.48 * x * x + 0.235 * x * x * x);
        let level = if most > 0.6 {
            0.6 + 0.4 * soft((most - 0.6) / 1.1)
        } else {
            most
        };
        let pale = smooth(2.2, 7.0, most) * 0.62;
        let share = level / most.max(1e-4);
        light.map(|c| {
            let c = c * share;
            let at = (c + (level - c) * pale).clamp(0.0, 1.0).sqrt() * 1024.0;
            let i = at as usize;
            self.0[i] + (self.0[i + 1] - self.0[i]) * at.fract()
        })
    }
}

struct Balloon {
    at: V3,
    way: V3,
    /// Around each axis, and how fast
    turn: V3,
    spin: V3,
    /// The string below, which has weight
    string: Vec<(V3, V3)>,
}

const PARTS: usize = 26;
const LONG: f32 = 0.085;
/// How much space each takes
const ROOM: f32 = 0.56;
/// After this, they fly away, and come back from below.
const ROUND: f32 = 48.0;

struct Balloons {
    view: View,
    room: Room,
    tone: Tone,
    meshes: Vec<Mesh>,
    /// Where the string is tied
    knots: Vec<V3>,
    all: Vec<Balloon>,
    seed: f32,
    chance: Chance,
    /// When the next breath of air comes
    gust: f32,
    lines: f32,
    /// How strong the wind is
    wind: f32,
    has_strings: bool,
}

/// How far they are to the sides, and if they are below each other on a narrow screen
fn places(wide: f32) -> ([V3; 3], f32) {
    match wide < 1.0 {
        true => (
            [[-0.25, 1.15, 0.0], [0.2, 0.0, 0.1], [-0.1, -1.15, 0.0]],
            1.0,
        ),
        false => (
            [[-1.18, 0.05, 0.0], [0.0, -0.04, 0.18], [1.18, 0.08, 0.0]],
            1.0,
        ),
    }
}

impl Balloons {
    fn new(ask: &Ask) -> Self {
        let sheet = ask.sheet();
        let all = read(include_bytes!("balloons.glb")).expect("our own file is complete");
        let (meshes, knots) = all.into_iter().unzip();
        let wide = ask.wide() / ask.high();
        let mut view = View::new(&sheet, 2);
        // All three fit, with some space around them.
        let far = match wide < 1.0 {
            true => (0.95 / wide).max(1.95) * 1.7,
            false => (2.05 / wide).max(0.95) * 1.75,
        };
        view.look([0.0, -0.35, far], [0.0, -0.1, 0.0]);
        let mut chance = Chance::new(ask.seed);
        let all = places(wide).0.map(|at| {
            let at = along(at, [0.0, -3.6, 0.0], 1.0);
            let turn = [0.0, chance.range(-0.9, 0.9), 0.0];
            Balloon {
                at,
                way: [0.0; 3],
                turn,
                spin: [0.0; 3],
                string: (0..PARTS)
                    .map(|k| along(at, [0.0, -1.0, 0.0], 0.55 + k as f32 * LONG))
                    .map(|p| (p, p))
                    .collect(),
            }
        });
        Self {
            view,
            room: Room::new(),
            tone: Tone::new(),
            meshes,
            knots,
            all: all.into(),
            seed: ask.seed as f32 % 61.0,
            chance,
            gust: 9.0,
            lines: ask.high(),
            wind: ask.number("wind"),
            has_strings: ask.is("strings"),
        }
    }

    fn place(balloon: &Balloon) -> Place {
        let [x, y, z] = balloon.turn;
        Place::at(balloon.at).turn(1, y).turn(0, x).turn(2, z)
    }

    /// Air, strings and each other move them.
    fn step(&mut self, time: f32, step: f32, wide: f32) {
        let (homes, _) = places(wide);
        let at = time % ROUND;
        let is_leaving = at > ROUND - 7.0;
        if time > self.gust {
            self.gust = time + self.chance.range(5.0, 11.0) / self.wind;
            let i = self.chance.below(3);
            let side = if self.chance.is(0.5) { 1.0 } else { -1.0 };
            self.all[i].spin[1] += side * self.chance.range(1.2, 3.4);
            self.all[i].way[0] += side * self.chance.range(0.05, 0.2);
        }
        for (i, home) in homes.iter().enumerate() {
            let own = self.seed + i as f32 * 17.3;
            let much = self.wind;
            let wind = |k: f32| (soft(time * 0.21 + k, own, 3) * 2.0 - 1.0) * much;
            let balloon = &mut self.all[i];
            // One after the other
            let is_gone = is_leaving && at - (ROUND - 7.0) > i as f32 * 0.7;
            let mut push = [wind(0.0) * 0.22, wind(40.0) * 0.16, wind(80.0) * 0.14];
            match is_gone {
                true => push[1] += 1.15,
                false => {
                    let back = less(*home, balloon.at);
                    push = along(push, [back[0], back[1] * 0.8, back[2]], 0.55);
                }
            }
            balloon.way = along(balloon.way, push, step);
            balloon.way = balloon.way.map(|v| v * (-0.75 * step).exp());
            balloon.at = along(balloon.at, balloon.way, step);
            // They like to show their front, and swing to the side that they move to.
            let turn = balloon.turn;
            let front = (turn[1] / TAU).round() * TAU + wind(120.0) * 0.55;
            let want = [
                balloon.way[2] * 0.4 - 0.03,
                front,
                -balloon.way[0] * 0.9 + wind(160.0) * 0.10,
            ];
            for k in 0..3 {
                let pull = [3.0, 0.42, 2.4][k];
                balloon.spin[k] += (want[k] - turn[k]) * pull * step;
                balloon.spin[k] *= (-[1.4, 0.5, 1.2][k] * step).exp();
                balloon.turn[k] += balloon.spin[k] * step;
            }
            // Above the screen, it comes back from below when the next round begins.
            if balloon.at[1] > 3.4 && !is_leaving {
                let to = [home[0], -3.6, home[2]];
                let shift = less(to, balloon.at);
                balloon.at = to;
                balloon.way = [0.0, 0.5, 0.0];
                for (p, old) in &mut balloon.string {
                    *p = along(*p, shift, 1.0);
                    *old = along(*old, shift, 1.0);
                }
            }
        }
        for i in 0..3 {
            for j in i + 1..3 {
                let apart = less(self.all[j].at, self.all[i].at);
                let far = dot(apart, apart).sqrt().max(0.01);
                if far < 2.0 * ROOM * 0.93 {
                    let push = (2.0 * ROOM * 0.93 - far) * 9.0 * step / far;
                    self.all[i].way = along(self.all[i].way, apart, -push);
                    self.all[j].way = along(self.all[j].way, apart, push);
                    self.all[i].spin[1] -= push * 0.5;
                    self.all[j].spin[1] += push * 0.5;
                }
            }
        }
        for (balloon, knot) in self.all.iter_mut().zip(&self.knots) {
            let tied = Self::place(balloon).point(*knot);
            for (p, old) in &mut balloon.string {
                let moved = less(*p, *old).map(|v| v * (-1.6 * step).exp());
                *old = *p;
                *p = along(along(*p, moved, 1.0), [0.0, -1.5, 0.0], step * step);
            }
            for _ in 0..14 {
                balloon.string[0].0 = tied;
                for k in 1..PARTS {
                    let (a, b) = (balloon.string[k - 1].0, balloon.string[k].0);
                    let way = less(b, a);
                    let far = dot(way, way).sqrt().max(1e-5);
                    let fix = (far - LONG) / far;
                    let (up, down) = if k == 1 { (0.0, 1.0) } else { (0.5, 0.5) };
                    balloon.string[k - 1].0 = along(a, way, fix * up);
                    balloon.string[k].0 = along(b, way, -fix * down);
                }
            }
        }
    }
}

impl Saver for Balloons {
    fn draw(&mut self, sheet: &mut Sheet, now: &Now) {
        let (w, h) = sheet.size();
        // Steps of the same length, however fast pictures are. After a pause, it goes on from where it was.
        let long = now.step.clamp(0.0, 0.1);
        let count = (long / 0.009).ceil().max(1.0);
        for k in 0..count as usize {
            let at = now.time - long + long * (k + 1) as f32 / count;
            self.step(at.max(0.0), long / count, w / h);
        }

        // A wall that a lamp shines on, in colors that change slowly
        let hue = now.time * 0.012 + self.seed;
        let hue = |k: f32| (hue + k).sin() * 0.5 + 0.5;
        let bright = [
            0.20 + 0.10 * hue(0.0),
            0.13 + 0.05 * hue(2.0),
            0.36 + 0.12 * hue(4.0),
        ];
        let wide = w / h;
        // It gets darker in both directions on its own, so a line of each is enough.
        const FEW: f32 = 512.0;
        let fall = |middle: f32, much: f32| -> Vec<f32> {
            let all = (0..=FEW as usize + 1).map(|i| i as f32 / FEW - middle);
            all.map(|x| (-x * x * much).exp()).collect()
        };
        let (over, down) = (fall(0.5, 1.35 * wide * wide), fall(0.42, 2.7));
        let at = |all: &[f32], x: f32| {
            let (i, t) = ((x * FEW) as usize, (x * FEW).fract());
            all[i] + (all[i + 1] - all[i]) * t
        };
        self.view
            .clear(|x, y| mix([0.018, 0.014, 0.04], bright, at(&over, x) * at(&down, y)));

        let (room, tone) = (&self.room, &self.tone);
        let spots: Vec<V3> = self.all.iter().map(|b| b.at).collect();
        for (i, (mesh, balloon)) in self.meshes.iter().zip(&self.all).enumerate() {
            let placed = mesh.clone().placed(&Self::place(balloon));
            self.view.draw(&placed, |hit| {
                let front = dot(hit.normal, hit.eye);
                // Seen from the side, normals can point away a bit.
                let normal = match front < 0.02 {
                    true => unit(along(hit.normal, hit.eye, 0.02 - front)),
                    false => hit.normal,
                };
                let front = dot(normal, hit.eye).clamp(0.0, 1.0);
                let way = less(normal.map(|n| n * 2.0 * front), hit.eye);
                let mut light = room.seen(way);
                // The others are reflected, too. Balls are close enough for that.
                for (j, at) in spots.iter().enumerate().filter(|(j, _)| *j != i) {
                    let to = less(*at, hit.at);
                    let ahead = dot(to, way);
                    if ahead > 0.0 {
                        let miss = (dot(to, to) - ahead * ahead).max(0.0).sqrt();
                        let much = smooth(0.52, 0.30, miss) * 0.8;
                        let other = scale(FOIL[j], 0.16 + 0.5 * way[1].max(0.0));
                        light = mix3(light, other, much);
                    }
                }
                // Creases reflect the foil beside them, so they are darker, and more of its color.
                let lit = hit.uv[0].clamp(0.0, 1.0);
                let edge = (1.0 - front).powi(5);
                let foil = FOIL[i];
                tone.shown([0, 1, 2].map(|k| {
                    let tint = foil[k] + (1.0 - foil[k]) * edge * 0.6;
                    light[k] * tint * (lit * lit + (1.0 - lit) * 0.35 * foil[k])
                }))
            });
        }
        let thick = (0.0042f32).max(0.0031 * 900.0 / self.lines.max(200.0));
        for balloon in self.all.iter().filter(|_| self.has_strings) {
            let mut string = Mesh::default();
            for pair in balloon.string.windows(2) {
                let way = unit(less(pair[1].0, pair[0].0));
                let x = unit(cross(way, [0.0, 0.0, 1.0]));
                let y = cross(x, way);
                let base = string.corners.len() as u32;
                for p in [pair[0].0, pair[1].0] {
                    for side in 0..4 {
                        let (sin, cos) = (side as f32 * PI / 2.0).sin_cos();
                        let normal = along(x.map(|v| v * cos), y, sin);
                        string.corners.push(Corner {
                            at: along(p, normal, thick),
                            normal,
                            uv: [0.0; 2],
                        });
                    }
                }
                for side in 0..4 {
                    let (a, b) = (base + side, base + (side + 1) % 4);
                    string.faces.extend([[a, b, a + 4], [b, b + 4, a + 4]]);
                }
            }
            self.view.draw(&string, |hit| {
                let light = 0.35 + 0.5 * dot(hit.normal, unit([-0.6, 0.6, 0.6])).max(0.0);
                [0.92 * light, 0.9 * light, light]
            });
        }
        self.view.onto(sheet);
    }
}

/// Like `mix`, but for light, which can be more than 1
fn mix3(a: Color, b: Color, t: f32) -> Color {
    along(a, less(b, a), t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn our_file() {
        let all = read(include_bytes!("balloons.glb")).unwrap();
        assert_eq!(all.len(), 3);
        for (mesh, knot) in &all {
            assert!(knot[1] < -0.5);
            assert!(mesh.corners.len() > 1000 && mesh.faces.len() > 2000);
            let most = |i: usize| {
                mesh.corners
                    .iter()
                    .map(|c| c.at[i].abs())
                    .fold(0.0, f32::max)
            };
            // About 1 high, and not flat
            assert!((0.5..0.75).contains(&most(1)), "{}", most(1));
            assert!(most(2) > 0.04, "{}", most(2));
            let long = |c: &Corner| dot(c.normal, c.normal).sqrt();
            assert!(mesh.corners.iter().all(|c| (long(c) - 1.0).abs() < 0.05));
        }
        assert!(read(b"glTF").is_none());
    }

    #[test]
    fn they_stay_in_sight_and_come_back() {
        let mut all = Balloons::new(&Ask::new((64, 40), 5));
        let (mut high, mut is_back) = (false, false);
        for i in 0..(ROUND * 1.6 * 60.0) as usize {
            let time = i as f32 / 60.0;
            all.step(time, 1.0 / 60.0, 1.6);
            let at = all.all[1].at;
            assert!(at.iter().all(|v| v.is_finite()));
            if (14.0..ROUND - 7.5).contains(&time) {
                assert!(at[0].abs() < 1.0 && at[1].abs() < 0.9, "{time}: {at:?}");
            }
            high |= at[1] > 2.0;
            is_back |= high && at[1].abs() < 0.6;
        }
        assert!(is_back);
    }
}
