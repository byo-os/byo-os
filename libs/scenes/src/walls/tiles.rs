//! Small pictures that are next to each other again and again, in the manner of old desktops. One of their pixels is as
//! large as one was on a screen of that time.

use std::f32::consts::TAU;

use super::{Ask, Group, Wall};
use crate::draw::{Color, Sheet, add, hex, hsv, mix, scale, smooth};
use crate::noise::{Chance, at, rough_tile, soft_tile};

const fn tile(
    (id, label): (&'static str, &'static str),
    themes: &'static [&'static str],
    light: &'static [u32],
    dark: &'static [u32],
    draw: fn(&mut Sheet, &Ask),
) -> Wall {
    Wall {
        id,
        label,
        group: Group::Pattern,
        themes,
        light,
        dark,
        draw,
    }
}

const OLD_MAC: &[&str] = &["cupertino-vintage"];
const MAC: &[&str] = &["cupertino-classic"];
const WIN3: &[&str] = &["redmond-vintage"];
const WIN9: &[&str] = &["redmond-classic"];
const SUN: &[&str] = &["mountain-view-classic"];

pub static ALL: &[Wall] = &[
    tile(
        ("pattern-gray", tr_later!("Desktop Gray")),
        &["cupertino-vintage", "palo-alto"],
        &[0xffffff, 0x000000],
        &[],
        |s, a| pixels(s, a, &["10", "01"]),
    ),
    tile(
        ("pattern-scales", tr_later!("Fish Scales")),
        OLD_MAC,
        &[0xdcdcec, 0x6a6a9c],
        &[0x26263c, 0x54547c],
        scales,
    ),
    tile(
        ("pattern-bricks", tr_later!("Small Bricks")),
        &["cupertino-vintage", "palo-alto"],
        &[0xffffff, 0x000000],
        &[],
        |s, a| {
            pixels(
                s,
                a,
                &[
                    "11111111", "10000000", "10000000", "10000000", "11111111", "00001000",
                    "00001000", "00001000",
                ],
            )
        },
    ),
    tile(
        ("pattern-clover", tr_later!("Clover")),
        &["cupertino-vintage", "pocket-quest"],
        &[0xe6f0dc, 0x4f7f4a],
        &[0x182418, 0x3d6a3a],
        |s, a| {
            pixels(
                s,
                a,
                &[
                    "01100110", "11111111", "11111111", "01100110", "01100110", "11111111",
                    "11111111", "01100110", "00000000", "00011000", "00000000", "00000000",
                ],
            )
        },
    ),
    tile(
        ("machines", tr_later!("Happy Machines")),
        MAC,
        &[0xa9a9d6, 0x9595c8, 0xbcbce4, 0x7f7fb6],
        &[0x34345a, 0x2b2b4e, 0x40406a, 0x1f1f3c],
        machines,
    ),
    tile(
        ("confetti", tr_later!("Confetti")),
        &["cupertino-classic", "gingerbread"],
        &[0xf6f3ee, 0xe4473f, 0xf5a81c, 0x3aa655, 0x2f7fd6, 0x9a4fc4],
        &[0x1c1b22, 0xe4473f, 0xf5a81c, 0x3aa655, 0x2f7fd6, 0x9a4fc4],
        confetti,
    ),
    tile(
        ("poppies", tr_later!("Poppies")),
        MAC,
        &[0x2f6b3c, 0xe63b2e, 0xff7a5a, 0x1b1b1b, 0x4b8f4f],
        &[0x10261a, 0x9c2820, 0xc2543e, 0x0a0a0a, 0x1f4a2c],
        flowers,
    ),
    tile(
        ("plaid", tr_later!("Flannel")),
        &["cupertino-classic", "captains-desk"],
        &[0xb9352f, 0x1f3d5a, 0xf0d9a0],
        &[0x521a1a, 0x0f1f30, 0x8a7a50],
        plaid,
    ),
    tile(
        ("tartan", tr_later!("Tartan")),
        WIN3,
        &[0x0a6b3a, 0x10204f, 0xd8232a, 0xf3d23b],
        &[],
        plaid,
    ),
    tile(
        ("castle", tr_later!("Castle Wall")),
        &["redmond-vintage", "save-point"],
        &[0xc0c0c0, 0xffffff, 0x808080, 0x404040],
        &[0x3a3a40, 0x56565e, 0x222226, 0x101012],
        castle,
    ),
    tile(
        ("zigzag", tr_later!("Zigzag")),
        WIN3,
        &[0x800080, 0x008080, 0xc0c0c0, 0x000080],
        &[],
        zigzag,
    ),
    tile(
        ("argyle", tr_later!("Argyle")),
        WIN3,
        &[0xc0c0c0, 0x808080, 0x000080, 0xffffff],
        &[0x202028, 0x34343f, 0x40407a, 0x8a8aa0],
        argyle,
    ),
    tile(
        ("thatch", tr_later!("Thatch")),
        WIN3,
        &[0xb5892f, 0xe0b95a, 0x6e4d12],
        &[0x4a3612, 0x6e5220, 0x241803],
        thatch,
    ),
    tile(
        ("houndstooth", tr_later!("Houndstooth")),
        WIN9,
        &[0xe9e6de, 0x2b2b2b],
        &[0x3a3a3a, 0x0e0e0e],
        houndstooth,
    ),
    tile(
        ("rivets", tr_later!("Blue Rivets")),
        &["redmond-classic", "rack-unit"],
        &[0x3b6ea5],
        &[0x1b3552],
        rivets,
    ),
    tile(
        ("blocks", tr_later!("Tumbling Blocks")),
        &["redmond-classic", "santa-clara"],
        &[0xd9c79a, 0xa98b4f, 0x6b5127],
        &[0x4c4a6b, 0x33314f, 0x1c1b31],
        blocks,
    ),
    tile(
        ("caustics", tr_later!("Pool Water")),
        WIN9,
        &[0x0e7fa8, 0x7fe3ee],
        &[0x04283c, 0x1d7f95],
        caustics,
    ),
    tile(
        ("carved", tr_later!("Carved Stone")),
        &["redmond-classic", "ea-nasir"],
        &[0x9a958a],
        &[0x3a3833],
        carved,
    ),
    tile(
        ("lattice", tr_later!("Lattice")),
        SUN,
        &[0xaab2c6, 0x8a93ab, 0xc6cddd],
        &[0x2b3040, 0x1d212e, 0x3b4257],
        lattice,
    ),
    tile(
        ("weave", tr_later!("Root Weave")),
        SUN,
        &[0x6f8fb0, 0x4f6d8e],
        &[0x26364a, 0x182433],
        |s, a| pixels(s, a, &["1000", "0010", "0100", "0001"]),
    ),
    tile(
        ("corduroy", tr_later!("Corduroy")),
        &["workstation-classic", "cupertino-pocket"],
        &[0xa3907a, 0x7d6b57, 0xbfae99],
        &[0x3b342c, 0x28231d, 0x4e463c],
        corduroy,
    ),
    tile(
        // Translators: A wallpaper that looks like wool
        ("knit", tr_later!("Knitted")),
        &["workstation-classic", "gingerbread"],
        &[0x5d7f8f, 0x3f5d6b, 0x86a8b7],
        &[0x22343c, 0x15232a, 0x34505c],
        knit,
    ),
    tile(
        ("droplets", tr_later!("Water Drops")),
        &["workstation-classic", "cupertino-pocket"],
        &[0x7c9a9c],
        &[0x263638],
        droplets,
    ),
    tile(
        ("rice-paper", tr_later!("Rice Paper")),
        &["workstation-classic", "ceramic", "illuminated"],
        &[0xe9e2cf, 0xb7a67f],
        &[0x2c2a26, 0x55503f],
        rice_paper,
    ),
    tile(
        ("granite", tr_later!("Granite")),
        &["mountain-view-studio"],
        &[0x8d8a94, 0x4e4a58, 0xc9c4cf],
        &[0x35333d, 0x1a1820, 0x595563],
        granite,
    ),
    tile(
        ("slate", tr_later!("Brushed Slate")),
        &["redwood-classic"],
        &[0x565660],
        &[0x26262c],
        slate,
    ),
    tile(
        ("tabs", tr_later!("Yellow Tabs")),
        &["menlo-classic"],
        &[0x336698, 0xffcb00, 0xffe57a, 0xb58e00],
        &[0x152c44, 0x94770a, 0xb89a34, 0x5a4700],
        tabs,
    ),
    tile(
        ("terrazzo", tr_later!("Terrazzo")),
        &["paper", "ceramic", "ea-nasir"],
        &[0xf5f1ea, 0xd9775a, 0x3f6f73, 0xe9b657, 0x2f2f38],
        &[0x22222a, 0xa4543c, 0x3f6f73, 0xa8803a, 0x8a8a96],
        terrazzo,
    ),
    tile(
        ("waves", tr_later!("Blue Waves")),
        &[],
        &[0x1f3f74, 0xf0efe6, 0x5f86b5],
        &[0x0c1a34, 0x6f83a8, 0x274268],
        seigaiha,
    ),
    tile(
        ("maze", tr_later!("Ten Print")),
        &[],
        &[0x4040e0, 0xa0a0ff],
        &[0x1c1c5c, 0x4c4ca4],
        ten_print,
    ),
    tile(
        ("circuits", tr_later!("Round Tracks")),
        &[],
        &[0xf4f4f0, 0x1f9d8b, 0xe8674a],
        &[0x14181a, 0x1f9d8b, 0xe8674a],
        tracks,
    ),
    tile(
        ("letters", tr_later!("Tiny Letters")),
        &[],
        &[0xf7f7f4, 0x00c000, 0xff3366, 0xffb800],
        &[0x101012, 0x00b000, 0xe02a58, 0xe0a800],
        small_logo,
    ),
    tile(
        ("pointers", tr_later!("Lost Pointers")),
        &[
            "redmond-vintage",
            "cupertino-vintage",
            "phosphor",
            "light-grid",
            "blueprint",
        ],
        &[0x6fa8a0, 0x000000, 0xffffff],
        &[0x1c3430, 0x000000, 0xb8c8c4],
        pointers,
    ),
];

/// Fills everything with a tile. The function gets a place in it.
fn fill(sheet: &mut Sheet, ask: &Ask, (w, h): (u32, u32), f: impl Fn(i32, i32) -> Color) {
    let all: Vec<[u8; 4]> = (0..w * h)
        .map(|i| {
            let [r, g, b] =
                f((i % w) as i32, (i / w) as i32).map(|c| (c.clamp(0.0, 1.0) * 255.0 + 0.5) as u8);
            [r, g, b, 255]
        })
        .collect();
    let width = sheet.map.width() as usize;
    crate::draw::rows(sheet.map.data_mut(), width * 4, |y, row| {
        let y = (y as u32 / ask.dot) % h;
        let line = &all[(y * w) as usize..][..w as usize];
        for (x, pixel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            *pixel = line[((x as u32 / ask.dot) % w) as usize];
        }
    });
}

/// Each row is a text with the number of a color for each pixel. Spaces are 0.
fn pixels(sheet: &mut Sheet, ask: &Ask, rows: &[&str]) {
    let size = (rows[0].len() as u32, rows.len() as u32);
    fill(sheet, ask, size, |x, y| {
        let c = rows[y as usize].as_bytes()[x as usize];
        ask.color(usize::from(c.saturating_sub(b'0')))
    });
}

/// How far it is between two places on something that begins again after `size`
fn round(a: f32, b: f32, size: f32) -> f32 {
    let d = (a - b).rem_euclid(size);
    d.min(size - d)
}

/// How high something is, with light from the upper left. It can begin again at the edges.
fn relief(f: impl Fn(i32, i32) -> f32, x: i32, y: i32) -> f32 {
    (f(x, y) - f(x - 1, y)) + (f(x, y) - f(x, y - 1))
}

fn scales(sheet: &mut Sheet, ask: &Ask) {
    fill(sheet, ask, (16, 16), |x, y| {
        let row = y / 8;
        let x = (x + row * 8) % 16;
        let far = (x as f32 - 7.5).hypot((y % 8) as f32);
        ask.color(usize::from(
            (7.0..8.1).contains(&far) || (y % 8 == 0 && !(1..15).contains(&x)),
        ))
    });
}

/// Stripes in both directions, as in woven cloth. The last color is for thin ones.
fn plaid(sheet: &mut Sheet, ask: &Ask) {
    let thin = ask.colors.len() - 1;
    let stripe = move |i: i32| match i {
        0..14 => 0,
        18..=25 | 30..=37 => 1,
        27..=28 => thin,
        44..46 | 50..52 if thin == 3 => 2,
        56..58 => thin,
        _ => 0,
    };
    fill(sheet, ask, (64, 64), |x, y| {
        // Which thread is on top
        let is_warp = (x + y) % 4 < 2;
        let (main, other) = (stripe(x), stripe(y));
        let color = mix(
            ask.color(main),
            ask.color(other),
            if is_warp { 0.18 } else { 0.82 },
        );
        scale(color, if is_warp { 1.04 } else { 0.95 })
    });
}

fn castle(sheet: &mut Sheet, ask: &Ask) {
    fill(sheet, ask, (32, 32), |x, y| {
        let row = y / 8;
        let long = if row % 2 == 0 { 16 } else { 12 };
        let x = (x + [0, 6, 8, 2][row as usize]) % 32;
        let (x, long) = match (long, x) {
            (12, 24..) => (x - 24, 8),
            (long, x) => (x % long, long),
        };
        match (x, y % 8) {
            (_, 7) => ask.color(3),
            (x, _) if x == long - 1 => ask.color(3),
            (0, _) | (_, 0) => ask.color(1),
            (_, 6) => ask.color(2),
            (x, _) if x == long - 2 => ask.color(2),
            (x, y) => match at(x + row * 50, y + row * 9 + long, 4) > 0.86 {
                true => ask.color(2),
                false => ask.color(0),
            },
        }
    });
}

fn zigzag(sheet: &mut Sheet, ask: &Ask) {
    fill(sheet, ask, (16, 32), |x, y| {
        let bend = if x < 8 { x } else { 15 - x };
        ask.color([0, 0, 0, 2, 1, 1, 1, 2][((y + bend).rem_euclid(32) / 2 % 8) as usize])
    });
}

fn argyle(sheet: &mut Sheet, ask: &Ask) {
    fill(sheet, ask, (32, 48), |x, y| {
        let (dx, dy) = (
            (x as f32 - 15.5).abs() / 16.0,
            (y as f32 - 23.5).abs() / 24.0,
        );
        let inside = dx + dy < 1.0;
        // Thin lines that go through the middle of the diamonds
        let (lx, ly) = (
            (x as f32 * 1.5 - y as f32).rem_euclid(48.0),
            (x as f32 * 1.5 + y as f32).rem_euclid(48.0),
        );
        let is_line = [lx, ly].iter().any(|l| (0.0..1.5).contains(l)) && y % 2 == 0;
        ask.color(match (is_line, inside) {
            (true, _) => 3,
            (_, true) => {
                if x < 16 {
                    1
                } else {
                    2
                }
            }
            _ => 0,
        })
    });
}

fn thatch(sheet: &mut Sheet, ask: &Ask) {
    fill(sheet, ask, (32, 32), |x, y| {
        let is_across = (x / 16 + y / 16) % 2 == 0;
        let (a, b) = if is_across {
            (x % 16, y % 16)
        } else {
            (y % 16, x % 16)
        };
        let edge = a == 0 || a == 15;
        ask.color(match b % 4 {
            0 => 1,
            3 => 2,
            _ if edge => 2,
            _ => 0,
        })
    });
}

fn houndstooth(sheet: &mut Sheet, ask: &Ask) {
    fill(sheet, ask, (16, 16), |x, y| {
        // Four dark threads and four light ones in both directions. Which one is on top goes along a diagonal.
        let (x, y) = (x / 2, y / 2);
        let is_warp = (x - y).rem_euclid(4) < 2;
        ask.color(usize::from(if is_warp { x % 8 < 4 } else { y % 8 < 4 }))
    });
}

fn rivets(sheet: &mut Sheet, ask: &Ask) {
    fill(sheet, ask, (64, 64), |x, y| {
        let high = |x: i32, y: i32| {
            let (x, y) = (x.rem_euclid(64), y.rem_euclid(64));
            let plate = [x, y, 63 - x, 63 - y].into_iter().min().unwrap_or(0).min(2) as f32 * 0.5;
            let (dx, dy) = ((x.min(63 - x) - 8) as f32, (y.min(63 - y) - 8) as f32);
            plate + (1.0 - (dx * dx + dy * dy) / 15.0).max(0.0).sqrt() * 2.2
        };
        let grain = rough_tile(x as f32 / 2.0, y as f32 / 16.0, 2, 32, 3) - 0.5;
        add(
            ask.color(0),
            [1.0; 3],
            relief(high, x, y) * 0.22 + grain * 0.07,
        )
    });
}

/// Cubes, or a pattern of diamonds, whichever one sees
fn blocks(sheet: &mut Sheet, ask: &Ask) {
    fill(sheet, ask, (32, 54), |x, y| {
        let side = |x: i32, y: i32| -> Option<usize> {
            let (dx, dy) = (x as f32 - 15.5, y as f32);
            let slant = dx.abs() * 9.0 / 16.0;
            match () {
                () if dy < 9.0 - slant => None,
                () if dy < 9.0 + 9.0 - slant => Some(0),
                () if dy < 27.0 + 9.0 - slant => Some(if dx < 0.0 { 1 } else { 2 }),
                () => None,
            }
        };
        let found = side(x, y).or_else(|| {
            let moved = (x + 16) % 32;
            side(moved, (y + 27) % 54)
        });
        ask.color(found.unwrap_or(0))
    });
}

fn caustics(sheet: &mut Sheet, ask: &Ask) {
    fill(sheet, ask, (128, 128), |x, y| {
        let (u, v) = (x as f32 / 16.0, y as f32 / 16.0);
        let wx = soft_tile(u, v, 8, 1) * 2.0;
        let wy = soft_tile(u, v, 8, 2) * 2.0;
        let a = (soft_tile(u + wx, v + wy, 8, 3) - 0.5).abs();
        let b = (soft_tile(u - wy, v + wx, 8, 4) - 0.5).abs();
        let light =
            (1.0 - a * 5.0).max(0.0).powi(2) * 0.55 + (1.0 - b * 5.0).max(0.0).powi(2) * 0.5;
        mix(ask.color(0), ask.color(1), light)
    });
}

/// A spiral with corners, cut into stone
fn carved(sheet: &mut Sheet, ask: &Ask) {
    const KEY: [&str; 12] = [
        "############",
        "............",
        ".#########..",
        ".#.......#..",
        ".#.#####.#..",
        ".#.#...#.#..",
        ".#.#.###.#..",
        ".#.#.....#..",
        ".#.#######..",
        ".#..........",
        ".###########",
        "............",
    ];
    fill(sheet, ask, (48, 48), |x, y| {
        let high = |x: i32, y: i32| {
            let (x, y) = (x.rem_euclid(48) / 4, y.rem_euclid(48) / 4);
            f32::from(KEY[y as usize].as_bytes()[x as usize] == b'#')
        };
        let grain = rough_tile(x as f32 / 3.0, y as f32 / 3.0, 3, 16, 5) - 0.5;
        let color = scale(ask.color(0), 0.88 + 0.12 * high(x, y) + grain * 0.22);
        add(color, [1.0; 3], relief(high, x, y) * 0.16)
    });
}

fn lattice(sheet: &mut Sheet, ask: &Ask) {
    fill(sheet, ask, (16, 16), |x, y| {
        let (a, b) = ((x + y) % 16, (x - y).rem_euclid(16));
        // Bands that go over and under each other
        let over = ((x + y) / 16 + (x - y + 16) / 16) % 2 == 0;
        let band = |i: i32| match i {
            0 => Some(2),
            1..4 => Some(0),
            4 => Some(1),
            _ => None,
        };
        let found = if over {
            band(a).or(band(b))
        } else {
            band(b).or(band(a))
        };
        found.map_or_else(|| scale(ask.color(1), 0.8), |i| ask.color(i))
    });
}

fn corduroy(sheet: &mut Sheet, ask: &Ask) {
    fill(sheet, ask, (48, 48), |x, y| {
        let color = ask.color([1, 0, 2, 2, 0, 1][(x % 6) as usize]);
        scale(color, 0.93 + 0.14 * at(x, y / 2, 8))
    });
}

fn knit(sheet: &mut Sheet, ask: &Ask) {
    fill(sheet, ask, (12, 10), |x, y| {
        // Each stitch is a V.
        let (side, slant) = if x < 6 { (x, x) } else { (11 - x, 11 - x) };
        let v = (y - slant).rem_euclid(10);
        ask.color(match (side, v) {
            (_, 0) => 1,
            (0, _) => 1,
            (_, 1..4) => 2,
            (_, 9) => 1,
            _ => 0,
        })
    });
}

/// Places that don't touch each other, on something that begins again after `size`
fn scatter(
    size: f32,
    count: usize,
    radius: impl Fn(&mut Chance) -> f32,
    seed: u64,
) -> Vec<(f32, f32, f32)> {
    let mut chance = Chance::new(seed);
    let mut all: Vec<(f32, f32, f32)> = Vec::new();
    for _ in 0..count {
        let r = radius(&mut chance);
        let (x, y) = (chance.one() * size, chance.one() * size);
        let far =
            |o: &(f32, f32, f32)| round(o.0, x, size).hypot(round(o.1, y, size)) > o.2 + r + 1.5;
        if all.iter().all(far) {
            all.push((x, y, r));
        }
    }
    all
}

/// From where the middle is to a pixel, the shorter way around
fn from(x: f32, middle: f32, size: f32) -> f32 {
    (x - middle + size * 1.5).rem_euclid(size) - size / 2.0
}

fn droplets(sheet: &mut Sheet, ask: &Ask) {
    let size = 160.0;
    let drops = scatter(size, 900, |c| 1.5 + 11.0 * c.one().powi(3), 5);
    fill(sheet, ask, (160, 160), |x, y| {
        let (x, y) = (x as f32, y as f32);
        let mut color = scale(
            ask.color(0),
            0.96 + 0.08 * soft_tile(x / 10.0, y / 10.0, 16, 2),
        );
        for (cx, cy, r) in &drops {
            let (dx, dy) = (from(x, *cx, size) / r, from(y, *cy, size) / r);
            let far = dx.hypot(dy);
            let below = (dx - 0.25).hypot(dy - 0.3);
            if far < 1.0 {
                color = add(ask.color(0), [1.0; 3], (dx + dy) * 0.16 + 0.05);
                color = add(
                    color,
                    [1.0; 3],
                    smooth(0.42, 0.15, (dx + 0.42).hypot(dy + 0.42)) * 0.7,
                );
                return color;
            }
            color = scale(color, 1.0 - 0.38 * smooth(1.05, 0.8, below));
        }
        color
    });
}

fn rice_paper(sheet: &mut Sheet, ask: &Ask) {
    let mut chance = Chance::new(8);
    let fibers: Vec<_> = (0..60)
        .map(|_| {
            (
                chance.one() * 192.0,
                chance.one() * 192.0,
                chance.one() * TAU,
                chance.range(8.0, 30.0),
                chance.range(-0.05, 0.05),
                chance.range(0.15, 0.6),
            )
        })
        .collect();
    let mut much = vec![0.0f32; 192 * 192];
    for (x, y, turn, long, bend, strong) in fibers {
        let (mut x, mut y, mut turn) = (x, y, turn);
        for _ in 0..(long * 2.0) as usize {
            let i = (x.rem_euclid(192.0) as usize).min(191)
                + (y.rem_euclid(192.0) as usize).min(191) * 192;
            much[i] = much[i].max(strong);
            x += turn.cos() * 0.5;
            y += turn.sin() * 0.5;
            turn += bend * 0.5;
        }
    }
    fill(sheet, ask, (192, 192), |x, y| {
        let soft = rough_tile(x as f32 / 24.0, y as f32 / 24.0, 5, 8, 9) - 0.5;
        let base = scale(ask.color(0), 1.0 + soft * 0.13);
        mix(base, ask.color(1), much[(y * 192 + x) as usize])
    });
}

fn granite(sheet: &mut Sheet, ask: &Ask) {
    fill(sheet, ask, (192, 192), |x, y| {
        let (u, v) = (x as f32 / 6.0, y as f32 / 6.0);
        let n = rough_tile(u, v, 3, 32, 11);
        let m = rough_tile(u / 2.0, v / 2.0, 4, 16, 12);
        let color = mix(ask.color(0), ask.color(1), smooth(0.50, 0.60, n));
        let color = mix(color, ask.color(2), smooth(0.56, 0.64, m));
        scale(color, 0.92 + 0.16 * at(x, y, 13))
    });
}

fn slate(sheet: &mut Sheet, ask: &Ask) {
    fill(sheet, ask, (256, 128), |x, y| {
        let line = rough_tile(x as f32 / 32.0, y as f32 * 8.0, 3, 8, 21) - 0.5;
        let fine = at(x / 9, y, 4) - 0.5;
        scale(ask.color(0), 1.0 + line * 0.16 + fine * 0.05)
    });
}

/// Smiling screens, and other things that stood on desks
fn machines(sheet: &mut Sheet, ask: &Ask) {
    const ALL: [[&str; 16]; 4] = [
        // A computer that is glad to see you
        [
            "................",
            "..111111111111..",
            "..122222222221..",
            "..120000000021..",
            "..120010010021..",
            "..120010010021..",
            "..120000000021..",
            "..120100001021..",
            "..120011110021..",
            "..120000000021..",
            "..122222222221..",
            "..111111111111..",
            "....13333331....",
            "..111111111111..",
            "..133333333331..",
            "..111111111111..",
        ],
        // A disk
        [
            "................",
            "..11111111111...",
            "..1212222212211.",
            "..1212213212221.",
            "..1212213212221.",
            "..1212222212221.",
            "..1211111112221.",
            "..1222222222221.",
            "..1211111111121.",
            "..1210000000121.",
            "..1213333330121.",
            "..1210000000121.",
            "..1213333000121.",
            "..1210000000121.",
            "..1111111111111.",
            "................",
        ],
        // A mouse with a tail
        [
            ".......1........",
            ".......1........",
            "........1.......",
            "........1.......",
            ".......1........",
            ".....11111......",
            "....1221221.....",
            "...122212221....",
            "...122212221....",
            "...111111111....",
            "...122222221....",
            "...122222221....",
            "...122222221....",
            "....1222221.....",
            ".....11111......",
            "................",
        ],
        // A cup of coffee
        [
            "................",
            ".....3..3.......",
            "......3..3......",
            ".....3..3.......",
            "................",
            "..1111111111....",
            "..12222222211...",
            "..1222222221.1..",
            "..1222222221.1..",
            "..1222222221.1..",
            "..12222222211...",
            "..1222222221....",
            "...12222221.....",
            "...11111111.....",
            ".11111111111....",
            "................",
        ],
    ];
    fill(sheet, ask, (64, 64), |x, y| {
        let (cell, x0, y0) = (x / 32 + y / 32 * 2, x % 32, y % 32);
        let (x0, y0) = (x0 - 8, y0 - 8);
        if !(0..16).contains(&x0) || !(0..16).contains(&y0) {
            return ask.color(0);
        }
        match ALL[cell as usize][y0 as usize].as_bytes()[x0 as usize] {
            b'1' => ask.color(3),
            b'2' => ask.color(2),
            b'3' => ask.color(1),
            _ => ask.color(0),
        }
    });
}

fn confetti(sheet: &mut Sheet, ask: &Ask) {
    let size = 192;
    let places = scatter(size as f32, 900, |_| 7.0, 9);
    let mut all = vec![0usize; size * size];
    let mut chance = Chance::new(4);
    for (x, y, _) in places {
        let turn = chance.one() * TAU;
        let (bend, color) = (chance.range(-0.25, 0.25), 1 + chance.below(5));
        let (mut px, mut py, mut turn) = (x - turn.cos() * 5.0, y - turn.sin() * 5.0, turn);
        for _ in 0..20 {
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let (x, y) = (
                    (px as i32 + dx).rem_euclid(192),
                    (py as i32 + dy).rem_euclid(192),
                );
                all[y as usize * size + x as usize] = color;
            }
            px += turn.cos() * 0.5;
            py += turn.sin() * 0.5;
            turn += bend;
        }
    }
    fill(sheet, ask, (192, 192), |x, y| {
        ask.color(all[y as usize * size + x as usize])
    });
}

fn flowers(sheet: &mut Sheet, ask: &Ask) {
    let size = 192.0;
    let mut places = scatter(size, 60, |_| 15.0, 21);
    places.extend(scatter(size, 300, |_| 8.0, 33));
    let mut chance = Chance::new(6);
    let turns: Vec<_> = places.iter().map(|_| chance.one() * TAU).collect();
    fill(sheet, ask, (192, 192), |x, y| {
        let (x, y) = (x as f32, y as f32);
        let mut color = mix(
            ask.color(0),
            ask.color(4),
            smooth(0.45, 0.7, soft_tile(x / 4.0, y / 12.0, 48, 3)) * 0.7,
        );
        for ((cx, cy, r), turn) in places.iter().zip(&turns).rev() {
            let (dx, dy) = (from(x, *cx, size) / r, from(y, *cy, size) / r);
            let (far, a) = (dx.hypot(dy), dy.atan2(dx) + turn);
            let rim = 0.84 + 0.14 * (a * 4.0).cos().abs() + 0.03 * (a * 23.0).sin();
            if far < rim {
                let petal = (a * 2.0).cos().abs();
                color = mix(
                    ask.color(1),
                    ask.color(2),
                    smooth(0.2, 1.0, far) * 0.55 + petal * 0.3,
                );
                color = scale(color, 0.86 + 0.14 * smooth(0.0, 0.5, (a * 2.0).sin().abs()));
                if far < 0.30 || (far < 0.44 && (a * 14.0).sin() > 0.2) {
                    color = ask.color(3);
                }
            } else if far < rim + 0.12 {
                color = scale(color, 0.72);
            }
        }
        color
    });
}

fn tabs(sheet: &mut Sheet, ask: &Ask) {
    fill(sheet, ask, (128, 96), |x, y| {
        let (x, y) = if y >= 48 {
            ((x + 64) % 128, y - 48)
        } else {
            (x, y)
        };
        let (x, y) = (x - 14, y - 10);
        let back = ask.color(0);
        let (light, dark) = (add(back, [1.0; 3], 0.08), scale(back, 0.84));
        match (x, y) {
            (0..34, 0..9) => {
                let knob = (3..8).contains(&x) && (2..7).contains(&y);
                match (x, y) {
                    (0, _) | (_, 0) => ask.color(2),
                    (33, _) => ask.color(3),
                    (3, _) | (_, 2) if knob => ask.color(3),
                    _ if knob => ask.color(2),
                    _ => ask.color(1),
                }
            }
            (0..70, 9..32) => match (x, y) {
                (0, _) | (_, 9) => light,
                (69, _) | (_, 31) => dark,
                _ => add(back, [1.0; 3], 0.035),
            },
            _ => back,
        }
    });
}

fn terrazzo(sheet: &mut Sheet, ask: &Ask) {
    let size = 256.0;
    let stones = scatter(size, 2400, |c| 2.0 + 15.0 * c.one().powi(3), 17);
    let mut chance = Chance::new(3);
    let more: Vec<_> = stones
        .iter()
        .map(|_| {
            (
                chance.one() * TAU,
                1 + chance.below(4),
                4 + chance.below(3),
                chance.range(0.55, 1.0),
            )
        })
        .collect();
    fill(sheet, ask, (256, 256), |x, y| {
        let (x, y) = (x as f32, y as f32);
        for ((cx, cy, r), (turn, color, sides, flat)) in stones.iter().zip(&more) {
            let (dx, dy) = (from(x, *cx, size) / r, from(y, *cy, size) / r);
            if dx.hypot(dy) > 1.0 {
                continue;
            }
            let (a, b) = (
                dx * turn.cos() + dy * turn.sin(),
                (dy * turn.cos() - dx * turn.sin()) / flat,
            );
            // A polygon whose sides aren't equally far away
            let inside = (0..*sides).all(|i| {
                let t = i as f32 / *sides as f32 * TAU;
                a * t.cos() + b * t.sin() < 0.60 + 0.22 * at(i as i32, *color as i32, *cx as u32)
            });
            if inside {
                return ask.color(*color);
            }
        }
        scale(ask.color(0), 0.985 + 0.03 * at(x as i32, y as i32, 2))
    });
}

/// Waves as on old prints: circles that cover each other
fn seigaiha(sheet: &mut Sheet, ask: &Ask) {
    fill(sheet, ask, (64, 32), |x, y| {
        let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
        // The lowest row that reaches here is in front.
        for row in (0..5).rev() {
            let cy = row as f32 * 16.0;
            let shift = if row % 2 == 0 { 0.0 } else { 32.0 };
            let dx = from(x, shift, 64.0);
            let far = dx.hypot(y - cy);
            if far < 32.0 && y <= cy {
                let ring = (far / 5.34) as i32;
                let edge = far % 5.34;
                let line = mix(
                    ask.color(0),
                    ask.color(1),
                    smooth(1.9, 1.3, (edge - 2.6).abs()),
                );
                return if ring == 5 {
                    mix(line, ask.color(2), 0.0)
                } else {
                    mix(line, ask.color(2), 0.12 * ring as f32 / 5.0)
                };
            }
        }
        ask.color(0)
    });
}

/// Every place has one of two strokes, and that makes a maze.
fn ten_print(sheet: &mut Sheet, ask: &Ask) {
    fill(sheet, ask, (512, 512), |x, y| {
        let is_left = at(x / 16, y / 16, 64) < 0.5;
        let (dx, dy) = (x % 16, y % 16);
        let far = if is_left {
            (dx - dy).abs()
        } else {
            (dx + dy - 15).abs()
        };
        ask.color(usize::from(far < 3))
    });
}

fn tracks(sheet: &mut Sheet, ask: &Ask) {
    fill(sheet, ask, (384, 384), |x, y| {
        let (i, k) = (x / 32, y / 32);
        let (dx, dy) = ((x % 32) as f32 + 0.5, (y % 32) as f32 + 0.5);
        let dx = if at(i, k, 5) < 0.5 { dx } else { 32.0 - dx };
        let far = dx.hypot(dy).min((32.0 - dx).hypot(32.0 - dy));
        let off = (far - 16.0).abs();
        let back = ask.color(0);
        let color = ask.color(1);
        let line = mix(color, back, smooth(1.0, 2.0, off));
        let all = mix(line, back, smooth(6.0, 7.0, off));
        let ring = mix(back, color, smooth(7.0, 6.0, off) * smooth(3.5, 4.5, off));
        let dot = smooth(3.4, 2.4, (dx - 16.0).hypot(dy)) * f32::from(at(i, k, 9) < 0.14);
        mix(mix(ring, all, smooth(3.0, 2.0, off)), ask.color(2), dot)
    });
}

fn small_logo(sheet: &mut Sheet, ask: &Ask) {
    const ROWS: [&str; 7] = [
        "1110.2..2..33.",
        "1..1.2..2.3..3",
        "1..1.2..2.3..3",
        "111...22..3..3",
        "1..1..22..3..3",
        "1..1..22..3..3",
        "1110..22...33.",
    ];
    fill(sheet, ask, (48, 40), |x, y| {
        let (x, y) = if y >= 20 {
            ((x + 24) % 48, y - 20)
        } else {
            (x, y)
        };
        let (x, y) = (x - 9, y - 6);
        if !(0..14).contains(&x) || !(0..7).contains(&y) {
            return ask.color(0);
        }
        ask.color(match ROWS[y as usize].as_bytes()[x as usize] {
            c @ b'1'..=b'3' => usize::from(c - b'0'),
            _ => 0,
        })
    });
}

fn pointers(sheet: &mut Sheet, ask: &Ask) {
    const ROWS: [&str; 16] = [
        "1..........",
        "11.........",
        "121........",
        "1221.......",
        "12221......",
        "122221.....",
        "1222221....",
        "12222221...",
        "122222221..",
        "1222211111.",
        "1221221....",
        "121.1221...",
        "11..1221...",
        "1....1221..",
        ".....1221..",
        "......11...",
    ];
    let mut chance = Chance::new(3);
    let places = scatter(144.0, 700, |_| 9.5, 12);
    let all: Vec<_> = places
        .iter()
        .map(|p| (p.0 as i32, p.1 as i32, chance.below(4)))
        .collect();
    fill(sheet, ask, (144, 144), |x, y| {
        for (cx, cy, turn) in &all {
            let (dx, dy) = ((x - cx).rem_euclid(144), (y - cy).rem_euclid(144));
            if dx >= 16 || dy >= 16 {
                continue;
            }
            let (a, b) = match turn {
                0 => (dx, dy),
                1 => (15 - dx, dy),
                2 => (dy, dx),
                _ => (dx, 15 - dy),
            };
            let c = ROWS[b as usize].as_bytes().get(a as usize);
            if let Some(c @ b'1'..=b'2') = c {
                return ask.color(usize::from(c - b'0'));
            }
        }
        ask.color(0)
    });
}

/// The carpet of an arcade, which is dark with everything that glows
pub fn carpet(sheet: &mut Sheet, ask: &Ask) {
    let size = 320.0;
    let places = scatter(size, 900, |c| c.range(9.0, 26.0), 77);
    let mut chance = Chance::new(5);
    let more: Vec<_> = places
        .iter()
        .map(|_| {
            (
                chance.below(5),
                chance.one() * TAU,
                hsv([0.90, 0.52, 0.14, 0.33, 0.76][chance.below(5)], 0.85, 1.0),
            )
        })
        .collect();
    fill(sheet, ask, (320, 320), |x, y| {
        let (x, y) = (x as f32, y as f32);
        let speck = at(x as i32, y as i32, 6);
        let mut color = add(
            hex(0x0c0820),
            [0.35, 0.3, 0.6],
            smooth(0.965, 1.0, speck) * 0.8,
        );
        for ((cx, cy, r), (kind, turn, own)) in places.iter().zip(&more) {
            let (dx, dy) = (from(x, *cx, size) / r, from(y, *cy, size) / r);
            if dx.hypot(dy) > 1.0 {
                continue;
            }
            let (a, b) = (
                dx * turn.cos() + dy * turn.sin(),
                dy * turn.cos() - dx * turn.sin(),
            );
            let far = a.hypot(b);
            let line = 2.0 / r;
            let off = match kind {
                // A ring, a wave, a triangle, a star, and a spiral
                0 => (far - 0.68).abs(),
                1 if a.abs() < 0.9 => (b - (a * 8.5).sin() * 0.24).abs() * 0.75,
                2 => {
                    let side = (0..3).map(|i| {
                        let t = i as f32 * TAU / 3.0;
                        a * t.cos() + b * t.sin()
                    });
                    (side.fold(f32::MIN, f32::max) - 0.44).abs()
                }
                3 => (far - 0.5 - 0.24 * (b.atan2(a) * 5.0).cos()).abs() * 0.8,
                4 => {
                    let t = (far * 1.5 - b.atan2(a) / TAU).rem_euclid(1.0);
                    (t - 0.5).abs() * 0.62 + if far > 0.92 { 1.0 } else { 0.0 }
                }
                _ => 1.0,
            };
            color = mix(color, *own, smooth(line * 1.1, line * 0.6, off));
        }
        color
    });
}
