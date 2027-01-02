//! Places for themes that look like a game, a terminal or a tablet of clay. All of them are our own.

use std::f32::consts::{PI, TAU};

use super::{Ask, Group, Wall};
use crate::draw::{Color, Ink, Sheet, add, mix, open, polygon, scale, smooth};
use crate::noise::{Chance, at, rough, soft};

type Name = (&'static str, &'static str);

const fn world(
    (id, label): Name,
    group: Group,
    themes: &'static [&'static str],
    light: &'static [u32],
    dark: &'static [u32],
    draw: fn(&mut Sheet, &Ask),
) -> Wall {
    Wall {
        id,
        label,
        group,
        themes,
        light,
        dark,
        draw,
    }
}

pub static ALL: &[Wall] = &[
    world(
        // Translators: The map of a game, seen from above
        ("overworld", tr_later!("Overworld")),
        Group::Scene,
        &["pocket-quest", "save-point"],
        &[0xdcecc0, 0x98b888, 0x3c6c68, 0x14282c],
        &[0x3c6c68, 0x2c5454, 0x1c3c40, 0x0c1a1e],
        overworld,
    ),
    world(
        // Translators: The characters that programs filled the screen with before there were windows
        ("character-cells", tr_later!("Character Cells")),
        Group::Pattern,
        &["text-mode"],
        &[0x0000aa, 0xaaaaaa],
        &[],
        cells,
    ),
    world(
        // Translators: A planet drawn with lines, as on old screens
        ("wire-planet", tr_later!("Wireframe Planet")),
        Group::Scene,
        &["phosphor", "hologram"],
        &[0x020a05, 0x4ce48c, 0xb8ffd4],
        &[],
        planet,
    ),
    world(
        // Translators: A tower of steps in Mesopotamia
        ("ziggurat", tr_later!("Ziggurat")),
        Group::Scene,
        &["ea-nasir"],
        &[0xf0b868, 0xd87848, 0x8c4a30, 0x4c2a1c, 0xfff0c8],
        &[0x3c3458, 0x8c4c50, 0x4c2c30, 0x1c1218, 0xf4e8d0],
        ziggurat,
    ),
];

/// 16 by 16 pixels, with the number of a color for each
const TREE: [&str; 16] = [
    "0000033333300000",
    "0003322222233000",
    "0032211122222300",
    "0322110122222230",
    "0321111222223230",
    "3221112222222323",
    "3211222222322223",
    "3222222232222323",
    "3222322222223233",
    "3232222322232323",
    "0323232232323230",
    "0332323333232330",
    "0013333223333100",
    "0011133223311100",
    "0001132222311000",
    "0000111111110000",
];
const HOUSE: [&str; 32] = [
    "00000000000000000000000000000000",
    "00000333333333333333333333300000",
    "00003222222222222222222222230000",
    "00032212221222122212221222123000",
    "00322222222222222222222222222300",
    "03221222122212221222122212221230",
    "03222222222222222222222222222230",
    "32122212221222122212221222122213",
    "32222222222222222222222222222223",
    "33333333333333333333333333333333",
    "03111111111111111111111111111130",
    "03000000000000000000000000000030",
    "03003333330003333330003333330030",
    "03003011130003222230003011130030",
    "03003011130032222223003011130030",
    "03003333330032222223003333330030",
    "03003011130032222223003011130030",
    "03003011130032223223003011130030",
    "03003333330032222223003333330030",
    "03000000000032222223000000000030",
    "03111111111132222223111111111130",
    "33333333333333333333333333333333",
    "01111111111110000001111111111110",
    "00000000000000000000000000000000",
    "00000000000000000000000000000000",
    "00000000000000000000000000000000",
    "00000000000000000000000000000000",
    "00000000000000000000000000000000",
    "00000000000000000000000000000000",
    "00000000000000000000000000000000",
    "00000000000000000000000000000000",
    "00000000000000000000000000000000",
];
const FLOWER: [&str; 8] = [
    "00000000", "00030000", "00313000", "03101300", "00313000", "00031100", "00010000", "00000000",
];

fn number(row: &str, x: i32) -> usize {
    usize::from(row.as_bytes()[x as usize].saturating_sub(b'0'))
}

/// What a tile of the map is
#[derive(Clone, Copy, PartialEq)]
enum Tile {
    Grass,
    High,
    Path,
    Water,
    Tree,
    House(i32, i32),
}

fn overworld(sheet: &mut Sheet, ask: &Ask) {
    let width = sheet.map.width() as usize;
    // Pixels are as large as on the screen of a small computer.
    let dot = ask.dot as i32 * 2;
    let (across, down) = (
        sheet.map.width() as i32 / dot / 16 + 1,
        sheet.map.height() as i32 / dot / 16 + 1,
    );
    let houses: Vec<(i32, i32)> = (0..5)
        .map(|i| {
            let x = (at(i, 1, 61) * (across - 3) as f32) as i32;
            let y = (i * 5 + 1 + (at(i, 2, 61) * 2.0) as i32) % (down - 2).max(1);
            (x, y)
        })
        .collect();
    // Paths go by all houses, and bend now and then.
    let path = |x: i32, y: i32| {
        houses.iter().any(|&(hx, hy)| {
            let front = hy + 2;
            let bend = hx + 1;
            (y == front && (x - bend).abs() < 9) || (x == bend + 8 && y > front && y < front + 6)
        })
    };
    let tile = |x: i32, y: i32| {
        if let Some(&(hx, hy)) = houses
            .iter()
            .find(|(hx, hy)| (*hx..hx + 2).contains(&x) && (*hy..hy + 2).contains(&y))
        {
            return Tile::House(x - hx, y - hy);
        }
        if path(x, y) {
            return Tile::Path;
        }
        let (fx, fy) = (x as f32, y as f32);
        let near_house = houses
            .iter()
            .any(|(hx, hy)| (-1..3).contains(&(x - hx)) && (-1..3).contains(&(y - hy)));
        if soft(fx / 6.0, fy / 5.0, 31) > 0.62 && !near_house {
            return Tile::Water;
        }
        if soft(fx / 5.0, fy / 4.0, 47) > 0.56 && !near_house {
            return Tile::Tree;
        }
        if soft(fx / 4.0, fy / 3.5, 53) > 0.6 {
            return Tile::High;
        }
        Tile::Grass
    };
    let map: Vec<Tile> = (-1..=down)
        .flat_map(|y| (-1..=across).map(move |x| (x, y)))
        .map(|(x, y)| tile(x, y))
        .collect();
    let of = |x: i32, y: i32| {
        let (x, y) = (x.clamp(-1, across), y.clamp(-1, down));
        map[((y + 1) * (across + 2) + x + 1) as usize]
    };
    let pixel = |px: i32, py: i32| -> usize {
        let (tx, ty) = (px / 16, py / 16);
        let (x, y) = (px % 16, py % 16);
        let grass = || match at(px / 8, py / 8, 71) {
            // A few blades
            v if v > 0.86 => match (x % 8, y % 8) {
                (2, 3) | (3, 4) | (5, 3) | (4, 4) => 1,
                _ => 0,
            },
            v if v < 0.025 => number(FLOWER[(y % 8) as usize], x % 8),
            _ => 0,
        };
        // How far the nearest edge to something else is
        let shore = |same: &dyn Fn(Tile) -> bool| {
            let mut far = 99;
            for (dx, dy, d) in [
                (-1, 0, x),
                (1, 0, 15 - x),
                (0, -1, y),
                (0, 1, 15 - y),
                (-1, -1, x.max(y)),
                (1, -1, (15 - x).max(y)),
                (-1, 1, x.max(15 - y)),
                (1, 1, (15 - x).max(15 - y)),
            ] {
                if !same(of(tx + dx, ty + dy)) {
                    far = far.min(d);
                }
            }
            far
        };
        match of(tx, ty) {
            Tile::Tree => match number(TREE[y as usize], x) {
                0 => grass(),
                c => c,
            },
            Tile::House(dx, dy) => number(HOUSE[(dy * 16 + y) as usize], dx * 16 + x),
            Tile::High => match (y % 8, (x + (y / 8) * 4) % 8) {
                (1, 3) | (2, 2..=3) | (3, 2) | (3, 4) | (4, 1) | (4, 4) => 2,
                (5, 1..=5) => 1,
                _ => 0,
            },
            Tile::Water => match shore(&|t| t == Tile::Water) {
                0 => 3,
                1 => 0,
                2 => 2,
                _ => match (y % 8, (x + (py / 8) * 5) % 16) {
                    (2, 2..=6) | (3, 1) | (3, 7) => 0,
                    (6, 9..=12) => 1,
                    _ => 2,
                },
            },
            Tile::Path => match shore(&|t| matches!(t, Tile::Path | Tile::House(..))) {
                0 => 2,
                1 => 1,
                _ => usize::from(at(px, py, 83) > 0.94),
            },
            Tile::Grass => grass(),
        }
    };
    crate::draw::rows(sheet.map.data_mut(), width * 4, |y, row| {
        for (x, out) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let color = ask.color(pixel(x as i32 / dot, y as i32 / dot));
            let [r, g, b] = color.map(|c| (c * 255.0 + 0.5) as u8);
            *out = [r, g, b, 255];
        }
    });
}

/// The lightest of three characters that are only dots: every fourth pixel, in every other row another one
fn cells(sheet: &mut Sheet, ask: &Ask) {
    let width = sheet.map.width() as usize;
    let colors = [0, 1].map(|i| ask.color(i).map(|c| (c * 255.0 + 0.5) as u8));
    let dot = ask.dot;
    crate::draw::rows(sheet.map.data_mut(), width * 4, |y, row| {
        // Lines were twice as high as pixels were wide.
        let y = y as u32 / dot / 2;
        for (x, out) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let x = x as u32 / dot;
            let is_on = (x + if y.is_multiple_of(2) { 0 } else { 2 }).is_multiple_of(4);
            let [r, g, b] = colors[usize::from(is_on)];
            *out = [r, g, b, 255];
        }
    });
}

/// A line that shines on an old screen
fn beam(sheet: &mut Sheet, points: &[(f32, f32)], color: Color, much: f32, wide: f32) {
    let Some(path) = open(points) else {
        return;
    };
    sheet.stroke(&path, &Ink::plain(color, 0.12 * much).lit(), wide * 5.0);
    sheet.stroke(&path, &Ink::plain(color, much), wide);
}

fn planet(sheet: &mut Sheet, ask: &Ask) {
    let (w, h) = sheet.size();
    let [back, line, bright] = [0, 1, 2].map(|i| ask.color(i));
    sheet.shade(|x, y| {
        let far = ((x / w - 0.5) * 1.2).hypot(y / h - 0.5);
        add(back, line, 0.05 * (1.0 - smooth(0.0, 0.8, far)))
    });
    let u = h / 900.0;
    let wide = (1.5 * u).max(1.0);
    let mut chance = Chance::new(1979);
    for _ in 0..170 {
        let (x, y) = (chance.range(0.0, w), chance.range(0.0, h));
        sheet.circle(
            x,
            y,
            chance.range(0.6, 1.5) * u,
            &Ink::plain(line, chance.range(0.2, 0.8)),
        );
    }
    let (cx, cy, r) = (w * 0.70, h * 0.46, h * 0.31);
    let (lean_sin, lean_cos) = 0.42f32.sin_cos();
    let (tilt_sin, tilt_cos) = (-0.35f32).sin_cos();
    // From longitude and latitude to the screen, and whether that is on our side
    let place = |lon: f32, lat: f32, up: f32| {
        let (x, y, z) = (lat.cos() * lon.sin(), lat.sin(), lat.cos() * lon.cos());
        let (y, z) = (y * lean_cos - z * lean_sin, y * lean_sin + z * lean_cos);
        let (x, y) = (x * tilt_cos - y * tilt_sin, x * tilt_sin + y * tilt_cos);
        (cx + x * r * up, cy - y * r * up, z)
    };
    let draw = |sheet: &mut Sheet, all: &[(f32, f32, f32)], front: f32, behind: f32, wide: f32| {
        // In pieces, so that those behind are fainter
        let mut start = 0;
        for i in 1..=all.len() {
            if i == all.len() || (all[i].2 > 0.0) != (all[start].2 > 0.0) {
                let end = (i + 1).min(all.len());
                let points: Vec<_> = all[start..end].iter().map(|p| (p.0, p.1)).collect();
                let much = if all[start].2 > 0.0 { front } else { behind };
                beam(sheet, &points, line, much, wide);
                start = i;
                if i == all.len() {
                    break;
                }
            }
        }
    };
    for i in 0..18 {
        let lon = i as f32 / 18.0 * TAU;
        let all: Vec<_> = (0..=60)
            .map(|j| place(lon, (j as f32 / 60.0 - 0.5) * PI, 1.0))
            .collect();
        draw(sheet, &all, 0.55, 0.10, wide);
    }
    for i in 1..12 {
        let lat = (i as f32 / 12.0 - 0.5) * PI;
        let all: Vec<_> = (0..=120)
            .map(|j| place(j as f32 / 120.0 * TAU, lat, 1.0))
            .collect();
        draw(sheet, &all, if i == 6 { 0.9 } else { 0.55 }, 0.10, wide);
    }
    // Mountains that stand out of it, where there is land
    for i in 0..90 {
        for j in 0..44 {
            let (lon, lat) = (
                i as f32 / 90.0 * TAU,
                ((j as f32 + 0.5) / 44.0 - 0.5) * PI * 0.94,
            );
            let high = rough(
                lon.sin() * 2.0 + 5.0,
                lat * 2.0 + lon.cos() * 2.0 + 5.0,
                3,
                5,
            );
            let (x, y, z) = place(lon, lat, 1.0);
            if high > 0.56 && z > 0.05 {
                let (x2, y2, _) = place(lon, lat, 1.0 + (high - 0.56) * 0.42);
                beam(sheet, &[(x, y), (x2, y2)], bright, 0.35 + z * 0.5, wide);
            }
        }
    }
    // An orbit with a ship on it
    for (size, lean) in [(1.45, 0.30), (1.72, -0.22)] {
        let all: Vec<_> = (0..=160)
            .map(|i| {
                let a = i as f32 / 160.0 * TAU;
                let (x, y) = (a.cos() * r * size, a.sin() * r * size * 0.24);
                let (sin, cos) = (lean as f32).sin_cos();
                let (px, py) = (cx + x * cos - y * sin, cy + x * sin + y * cos);
                let hidden = a.sin() < 0.0 && (px - cx).hypot(py - cy) < r;
                (px, py, if hidden { -1.0 } else { 1.0 })
            })
            .collect();
        draw(sheet, &all, 0.65, 0.0, wide * 0.9);
        let (x, y, _) = all[22];
        sheet.glow(x, y, 16.0 * u, line, 0.5);
        sheet.circle(x, y, 4.0 * u, &Ink::plain(bright, 1.0));
        let d = 13.0 * u;
        for (a, b) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
            let corner = [
                (x + a * d, y + b * d * 0.45),
                (x + a * d, y + b * d),
                (x + a * d * 0.45, y + b * d),
            ];
            beam(sheet, &corner, bright, 0.9, wide);
        }
    }
    // The ground below us, with hills far away
    let ground = h * 0.86;
    for i in 0..26 {
        let t = i as f32 / 25.0;
        let row = ground + (h - ground) * t * t * 1.3;
        let points: Vec<_> = (0..=90)
            .map(|j| {
                let x = j as f32 / 90.0;
                let hill = rough(x * 7.0 + 3.0, t * 5.0, 3, 19) - 0.42;
                (x * w, row - hill.max(0.0) * h * 0.26 * (1.0 - t * 0.3))
            })
            .collect();
        // Nothing behind a hill can be seen.
        let mut area = points.clone();
        area.extend([(w, h), (0.0, h)]);
        if let Some(area) = polygon(&area) {
            sheet.fill(&area, &Ink::plain(back, 1.0));
        }
        beam(sheet, &points, line, 0.28 + 0.5 * t, wide);
    }
    // Lines of the picture tube
    let every = (3.0 * u).max(2.0);
    sheet.change(|_, y, c| match y.rem_euclid(every) < every * 0.4 {
        true => scale(c, 0.72),
        false => c,
    });
}

/// Bricks of clay in the light of the evening, from the left
fn ziggurat(sheet: &mut Sheet, ask: &Ask) {
    let (w, h) = sheet.size();
    let [low, high, clay, dark, sun] = [0, 1, 2, 3, 4].map(|i| ask.color(i));
    let ground = h * 0.74;
    let (sx, sy) = (w * 0.24, h * 0.50);
    sheet.shade(|x, y| {
        let t = (y / ground).min(1.0);
        let haze = rough(x / w * 3.0, y / h * 16.0, 4, 7);
        let sky = mix(
            mix(high, dark, 0.35 * (1.0 - t)),
            low,
            smooth(0.25, 1.0, t + (haze - 0.5) * 0.35),
        );
        let far = (x - sx).hypot(y - sy) / h;
        add(sky, sun, 0.42 * (-far * 4.5).exp())
    });
    if !ask.is_light {
        let mut chance = Chance::new(1750);
        for _ in 0..240 {
            let (x, y) = (chance.range(0.0, w), chance.range(0.0, h * 0.5));
            let size = chance.range(0.5, 1.4) * h / 900.0;
            sheet.circle(x, y, size, &Ink::plain(sun, chance.range(0.2, 0.9)));
        }
    }
    sheet.circle(sx, sy, h * 0.055, &Ink::plain(sun, 1.0));
    // Hills behind the river
    for (i, (base, size)) in [(0.70, 0.07), (0.73, 0.05)].into_iter().enumerate() {
        let mut points: Vec<_> = (0..=160)
            .map(|j| {
                let x = j as f32 / 160.0;
                let y = base - rough(x * 4.0 + i as f32 * 9.0, 2.0, 4, 23) * size;
                (x * w, y * h)
            })
            .collect();
        points.extend([(w, h), (0.0, h)]);
        if let Some(hill) = polygon(&points) {
            let color = mix(low, clay, 0.34 + i as f32 * 0.22);
            sheet.fill(&hill, &Ink::plain(color, 1.0));
        }
    }
    // Steps, from the lowest
    let middle = w * 0.68;
    let u = h / 900.0;
    let bricks =
        |sheet: &mut Sheet, x0: f32, x1: f32, top: f32, bottom: f32, slope: f32, light: f32| {
            let (rows, high) = (
                ((bottom - top) / (9.0 * u)).round().max(1.0) as i32,
                bottom - top,
            );
            for row in 0..rows {
                let (a, b) = (row as f32 / rows as f32, (row + 1) as f32 / rows as f32);
                let (y0, y1) = (top + high * a, top + high * b);
                let out = |t: f32| slope * t;
                let mut x = x0 - out(a) - if row % 2 == 0 { 0.0 } else { 11.0 * u };
                while x < x1 + out(a) {
                    let (l, r) = (x.max(x0 - out(a)), (x + 22.0 * u).min(x1 + out(a)));
                    let chance = at((x / u) as i32, (y0 / u) as i32, 91);
                    // Every now and then, a wall sticks out.
                    let rib = (((x - x0) / (66.0 * u)).floor() as i32).rem_euclid(2) as f32;
                    let much = (light - 0.36 * (l - x0) / (x1 - x0) + (chance - 0.5) * 0.14
                        - rib * 0.10)
                        .clamp(0.0, 1.0);
                    let color = mix(dark, mix(clay, low, 0.55), much);
                    if r > l {
                        sheet.rect(l, y0, r - l + 0.6, y1 - y0 + 0.6, &Ink::plain(color, 1.0));
                        sheet.rect(l, y1 - 1.3 * u, r - l, 1.3 * u, &Ink::plain(dark, 0.28));
                        sheet.rect(r - 1.2 * u, y0, 1.2 * u, y1 - y0, &Ink::plain(dark, 0.2));
                    }
                    x += 22.0 * u;
                }
            }
        };
    let steps = [(330.0, 150.0), (245.0, 105.0), (168.0, 78.0), (98.0, 62.0)];
    let mut bottom = ground + 30.0 * u;
    for (half, high) in steps {
        let (half, high) = (half * u, high * u);
        let top = bottom - high;
        bricks(
            sheet,
            middle - half,
            middle + half,
            top,
            bottom,
            12.0 * u,
            0.98,
        );
        // Light on its edge
        sheet.rect(
            middle - half - 2.0 * u,
            top - 3.0 * u,
            half * 2.0 + 4.0 * u,
            4.0 * u,
            &Ink::plain(mix(low, sun, 0.5), 0.9),
        );
        bottom = top;
    }
    // The house of the god, with a door
    sheet.rect(
        middle - 20.0 * u,
        bottom - 2.0 * u,
        40.0 * u,
        62.0 * u,
        &Ink::plain(mix(dark, [0.0; 3], 0.3), 1.0),
    );
    // Stairs go up in the middle, from three sides below.
    let (foot, head) = (ground + 30.0 * u, ground + 30.0 * u - 333.0 * u);
    let steps = 46;
    for i in 0..steps {
        let t = i as f32 / steps as f32;
        let y = foot + (head - foot) * t;
        let half = (30.0 - 12.0 * t) * u;
        let high = (foot - head) / steps as f32;
        sheet.rect(
            middle - half,
            y - high,
            half * 2.0,
            high * 0.55,
            &Ink::plain(mix(low, sun, 0.25), 1.0),
        );
        sheet.rect(
            middle - half,
            y - high * 0.45,
            half * 2.0,
            high * 0.45,
            &Ink::plain(dark, 0.9),
        );
        for side in [-1.0, 1.0] {
            sheet.rect(
                middle + side * half - 4.0 * u,
                y - high - 5.0 * u,
                8.0 * u,
                high + 1.0,
                &Ink::plain(mix(dark, clay, if side < 0.0 { 1.0 } else { 0.5 }), 1.0),
            );
        }
    }
    // Sand in front of it, with the traces of the wind
    let shore = |x: f32| ground + 22.0 * u + (rough(x / w * 3.0, 9.0, 3, 41) - 0.5) * 40.0 * u;
    sheet.change(|x, y, c| {
        let top = shore(x);
        if y < top {
            return c;
        }
        let t = (y - top) / (h - top);
        let wind = (y / u * (0.5 - 0.3 * t) + soft(x / u / 90.0, y / u / 40.0, 43) * 22.0).sin();
        let grain = at(x as i32, y as i32, 45) - 0.5;
        let sand = mix(mix(low, clay, 0.35 + 0.45 * t), dark, 0.10 + t * 0.35);
        scale(sand, 1.0 + wind * 0.05 * (0.4 + t) + grain * 0.07)
    });
    palms(sheet, (w * 0.09, h * 0.90), u * 1.25, dark);
    palms(sheet, (w * 0.16, h * 0.86), u * 0.9, dark);
    palms(sheet, (w * 0.93, h * 0.92), u * 1.1, dark);
    ingots(sheet, (w * 0.33, h * 0.89), u, (clay, dark, sun));
}

fn palms(sheet: &mut Sheet, (x, y): (f32, f32), u: f32, color: Color) {
    let ink = Ink::plain(mix(color, [0.0; 3], 0.25), 1.0);
    let top = (x + 26.0 * u, y - 210.0 * u);
    let trunk: Vec<_> = (0..=12)
        .map(|i| {
            let t = i as f32 / 12.0;
            (x + 26.0 * u * t * t, y - 210.0 * u * t)
        })
        .collect();
    for part in trunk.windows(2) {
        sheet.line(part[0], part[1], 9.0 * u, &ink);
    }
    for i in 0..11 {
        let a = -PI * 0.5 + (i as f32 - 5.0) * 0.46;
        let long = 92.0 * u;
        let bend = |t: f32| {
            (
                top.0 + a.cos() * long * t,
                top.1 + a.sin() * long * t * 0.75 + 62.0 * u * t * t,
            )
        };
        for j in 1..14 {
            let t = j as f32 / 14.0;
            let (px, py) = bend(t);
            let size = 24.0 * u * (PI * (t * 0.85 + 0.1)).sin();
            for side in [-0.5, 0.5] {
                sheet.line(
                    (px, py),
                    (px + side * size * 0.9 + a.cos() * 7.0 * u, py + size),
                    2.2 * u,
                    &ink,
                );
            }
            sheet.line(bend(t - 1.0 / 14.0), (px, py), 3.0 * u, &ink);
        }
    }
}

/// Copper, in bars that look like the hide of an ox. Whether it is good copper is another question.
fn ingots(sheet: &mut Sheet, (x, y): (f32, f32), u: f32, (clay, dark, sun): (Color, Color, Color)) {
    let copper = mix(clay, [0.86, 0.42, 0.20], 0.75);
    let green = [0.28, 0.55, 0.46];
    for (i, (dx, dy)) in [
        (0.0, 0.0),
        (92.0, 3.0),
        (184.0, -2.0),
        (46.0, -24.0),
        (138.0, -22.0),
        (92.0, -46.0),
    ]
    .into_iter()
    .enumerate()
    {
        let (x, y) = (x + dx * u, y + dy * u);
        let shape = |up: f32| {
            let (a, b) = (52.0 * u, 13.0 * u);
            [
                (x - a, y - b - up),
                (x - a * 0.72, y - b * 0.62 - up),
                (x + a * 0.72, y - b * 0.62 - up),
                (x + a, y - b - up),
                (x + a * 0.84, y - up),
                (x + a, y + b - up),
                (x + a * 0.72, y + b * 0.62 - up),
                (x - a * 0.72, y + b * 0.62 - up),
                (x - a, y + b - up),
                (x - a * 0.84, y - up),
            ]
        };
        for step in 0..9 {
            if let Some(path) = polygon(&shape(step as f32 * u)) {
                let color = match step {
                    0 => mix(dark, [0.0; 3], 0.4),
                    8 => mix(copper, if i % 3 == 1 { green } else { sun }, 0.30),
                    _ => mix(copper, dark, 0.5),
                };
                sheet.fill(&path, &Ink::plain(color, 1.0));
            }
        }
    }
}
