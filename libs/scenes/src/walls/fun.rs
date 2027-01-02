//! Pictures that don't take themselves seriously

use std::f32::consts::{PI, TAU};

use tiny_skia::PathBuilder;

use super::{Ask, Group, Wall, tiles};
use crate::draw::{
    Color, Ink, Sheet, add, below, curve, hex, mix, open, polygon, put, ramp, rounded, scale,
    smooth,
};
use crate::noise::{Chance, at, rough, soft};
use crate::text::{self, Font};

const fn fun(
    (id, label): (&'static str, &'static str),
    themes: &'static [&'static str],
    light: &'static [u32],
    dark: &'static [u32],
    draw: fn(&mut Sheet, &Ask),
) -> Wall {
    Wall {
        id,
        label,
        group: Group::Fun,
        themes,
        light,
        dark,
        draw,
    }
}

pub static ALL: &[Wall] = &[
    fun(
        ("sheep-hill", tr_later!("Good Grazing")),
        &["redmond-blue"],
        &[0x6fb7ee, 0xdff1fb, 0x8cc63f, 0x4e8f2a, 0xffffff],
        &[0x10183a, 0x33406e, 0x2f5a3c, 0x17331f, 0xb9c2dd],
        sheep_hill,
    ),
    fun(
        ("sky-whale", tr_later!("Sky Whale")),
        &["cupertino-pinstripe"],
        &[0xffc9a8, 0xf7e2d0, 0x3f5f8f, 0xf4f0ea],
        &[0x141a3c, 0x40386e, 0x6b86b8, 0xc9d2e8],
        sky_whale,
    ),
    fun(
        // Translators: Driving a car into the sunset
        ("sunset-drive", tr_later!("Sunset Drive")),
        &[],
        &[0x1a0b3b, 0xff3d8b, 0xffd23f, 0x35e0ff],
        &[],
        sunset_drive,
    ),
    fun(
        ("night-shift", tr_later!("Night Shift")),
        &["menlo-classic", "redmond-vintage", "light-grid"],
        &[0x0b0f2a, 0x2b2a5c, 0xffd873],
        &[],
        night_shift,
    ),
    fun(
        ("arcade-carpet", tr_later!("Arcade Carpet")),
        &[],
        &[0],
        &[],
        tiles::carpet,
    ),
    fun(
        ("solo-cup", tr_later!("Paper Cup")),
        &["redmond-classic"],
        &[0xfbfbf8, 0x18a8b0, 0x5f2f9e],
        &[0x1a1a20, 0x18a8b0, 0x8f5fd0],
        paper_cup,
    ),
    fun(
        ("memphis", tr_later!("Saturday Morning")),
        &["mountain-view-studio", "sketchbook"],
        &[0xffd9e6, 0x24252e, 0xffc93c, 0x1fb5ad, 0xff5d5d, 0x6a5cff],
        &[0x2b2140, 0xf4eefc, 0xffc93c, 0x1fb5ad, 0xff5d5d, 0x8f84ff],
        memphis,
    ),
    fun(
        ("bath-time", tr_later!("Bath Time")),
        &["redmond-glass", "ceramic"],
        &[0x8fdcec, 0x4fb4d6, 0xffd21f, 0xf58a1f],
        &[0x123a52, 0x0b2438, 0xd6ac14, 0xc26a12],
        bath_time,
    ),
    fun(
        ("cat-stars", tr_later!("Cat Among the Stars")),
        &["redwood-classic", "captains-desk"],
        &[0x0a1030, 0x27386e, 0xfff3cf],
        &[],
        cat_stars,
    ),
    fun(
        ("teapot", tr_later!("Somewhere Beyond Mars")),
        &["mountain-view-classic", "workstation-classic"],
        &[0x0b0c1c, 0xe7e3da, 0xc4603f],
        &[],
        teapot,
    ),
    fun(
        ("calm-screen", tr_later!("Everything Is Fine")),
        &["redmond-classic", "text-mode"],
        &[0x0a2f9e, 0xffffff],
        &[],
        calm_screen,
    ),
    fun(
        ("paper-planes", tr_later!("Paper Planes")),
        &["cupertino-classic", "sketchbook"],
        &[0xbfe3f5, 0xeaf6fb, 0xffffff, 0x8fb4c9],
        &[0x17263c, 0x24405c, 0xc9d8e6, 0x6c86a0],
        paper_planes,
    ),
    fun(
        ("dino", tr_later!("No Connection")),
        &["cupertino-vintage"],
        &[0xf7f7f7, 0x535353, 0xd6d6d6],
        &[0x202124, 0xacacac, 0x4a4b4f],
        dino,
    ),
    fun(
        ("windows-all-the-way", tr_later!("Windows All the Way Down")),
        &["redmond-vintage", "cupertino-classic"],
        &[0x008080, 0xc0c0c0, 0x000080],
        &[0x0a3434, 0x6a6a70, 0x1a1a50],
        all_the_way,
    ),
    fun(
        ("sleepy-moon", tr_later!("Sleepy Moon")),
        &[],
        &[0x2a2f6b, 0x6f6bb0, 0xffe9b0],
        &[],
        sleepy_moon,
    ),
];

fn shadow(sheet: &mut Sheet, path: &tiny_skia::Path, far: f32, much: f32) {
    for s in 1..8 {
        let all = put(0.0, far * s as f32 / 7.0, 0.0, 1.0);
        sheet.place(path, &Ink::plain([0.0, 0.0, 0.1], much / 7.0), all);
    }
}

/// A cloud of circles with a flat bottom
pub fn puff(sheet: &mut Sheet, x: f32, y: f32, size: f32, top: Color, low: Color, alpha: f32) {
    let parts: [(f32, f32, f32); 5] = [
        (-0.95, 0.05, 0.34),
        (-0.45, -0.22, 0.48),
        (0.12, -0.38, 0.56),
        (0.62, -0.12, 0.42),
        (1.05, 0.08, 0.30),
    ];
    let mut path = PathBuilder::new();
    for (dx, dy, r) in parts {
        path.push_circle(
            x + dx * size,
            y + (dy + 0.3 - r.max(0.3)) * size + r * size * 0.3,
            r * size,
        );
    }
    let Some(path) = path.finish() else { return };
    let bounds = path.bounds();
    let ink = Ink::linear(
        (0.0, bounds.top()),
        (0.0, bounds.bottom()),
        &[(0.0, top, alpha), (1.0, low, alpha)],
    );
    sheet.fill(&path, &ink);
}

pub fn sheep(sheet: &mut Sheet, x: f32, y: f32, size: f32, wool: Color, is_left: bool) {
    let side = if is_left { -1.0 } else { 1.0 };
    let dark = hex(0x33302f);
    sheet.rect(
        x - size * 1.1,
        y + size * 0.96,
        size * 2.2,
        size * 0.10,
        &Ink::plain([0.0, 0.1, 0.0], 0.20),
    );
    for leg in [-0.52, -0.26, 0.30, 0.54] {
        sheet.rect(
            x + (leg - 0.06) * size,
            y + size * 0.35,
            size * 0.13,
            size * 0.66,
            &Ink::plain(dark, 1.0),
        );
    }
    let mut body = PathBuilder::new();
    for i in 0..11 {
        let a = i as f32 / 11.0 * TAU;
        body.push_circle(
            x + a.cos() * size * 0.66,
            y + a.sin() * size * 0.36,
            size * 0.30,
        );
    }
    body.push_circle(x, y, size * 0.52);
    if let Some(body) = body.finish() {
        let all = [(0.0, wool, 1.0), (1.0, scale(wool, 0.80), 1.0)];
        sheet.fill(
            &body,
            &Ink::linear((x, y - size * 0.7), (x, y + size * 0.7), &all),
        );
    }
    let (hx, hy) = (x + side * size * 0.98, y - size * 0.18);
    let ear = put(hx - side * size * 0.20, hy - size * 0.10, side * -0.5, 1.0);
    if let Some(path) = PathBuilder::from_circle(0.0, 0.0, size * 0.13) {
        sheet.place(&path, &Ink::plain(dark, 1.0), ear.pre_scale(1.7, 0.8));
    }
    if let Some(path) = rounded(
        hx - size * 0.22,
        hy - size * 0.26,
        size * 0.44,
        size * 0.58,
        size * 0.2,
    ) {
        sheet.fill(&path, &Ink::plain(dark, 1.0));
    }
    sheet.circle(
        hx - side * size * 0.06,
        hy - size * 0.28,
        size * 0.20,
        &Ink::plain(wool, 1.0),
    );
    sheet.circle(
        hx + side * size * 0.08,
        hy - size * 0.02,
        size * 0.055,
        &Ink::plain([1.0; 3], 1.0),
    );
    sheet.circle(
        hx + side * size * 0.10,
        hy - size * 0.01,
        size * 0.028,
        &Ink::plain([0.0; 3], 1.0),
    );
}

fn hill(sheet: &mut Sheet, points: &[(f32, f32)], top: Color, low: Color) {
    let (w, h) = sheet.size();
    let all: Vec<_> = points.iter().map(|(x, y)| (x * w, y * h)).collect();
    let Some(path) = below(&all, h * 1.1) else {
        return;
    };
    let from = path.bounds().top();
    let ink = Ink::linear(
        (0.0, from),
        (0.0, from + h * 0.45),
        &[(0.0, top, 1.0), (1.0, low, 1.0)],
    );
    sheet.fill(&path, &ink);
}

fn sheep_hill(sheet: &mut Sheet, ask: &Ask) {
    let (w, h) = sheet.size();
    let [sky, low, grass, deep, wool] = [0, 1, 2, 3, 4].map(|i| ask.color(i));
    sheet.shade(|_, y| mix(sky, low, smooth(0.0, 0.8, y / h)));
    if !ask.is_light {
        stars(sheet, 240, 0.55, 4);
    }
    for (x, y, size, alpha) in [
        (0.16, 0.20, 0.10, 0.95),
        (0.47, 0.12, 0.06, 0.8),
        (0.80, 0.25, 0.12, 0.95),
        (0.63, 0.36, 0.05, 0.6),
    ] {
        puff(
            sheet,
            w * x,
            h * y,
            h * size,
            mix(wool, [1.0; 3], 0.3),
            mix(wool, sky, 0.35),
            alpha,
        );
    }
    hill(
        sheet,
        &[
            (-0.1, 0.62),
            (0.15, 0.54),
            (0.42, 0.63),
            (0.70, 0.52),
            (1.1, 0.60),
        ],
        mix(grass, low, 0.45),
        mix(deep, low, 0.25),
    );
    hill(
        sheet,
        &[
            (-0.1, 0.80),
            (0.20, 0.72),
            (0.50, 0.74),
            (0.78, 0.60),
            (1.1, 0.66),
        ],
        grass,
        deep,
    );
    for (x, y, size, is_left) in [
        (0.30, 0.705, 0.030, true),
        (0.62, 0.66, 0.026, false),
        (0.86, 0.60, 0.032, true),
        (0.47, 0.80, 0.048, false),
        (0.16, 0.84, 0.056, false),
        (0.73, 0.79, 0.058, true),
    ] {
        sheep(sheet, w * x, h * y, h * size, wool, is_left);
    }
    // One has found out how clouds are made.
    sheep(sheet, w * 0.345, h * 0.235, h * 0.034, wool, true);
    puff(
        sheet,
        w * 0.35,
        h * 0.30,
        h * 0.07,
        mix(wool, [1.0; 3], 0.3),
        mix(wool, sky, 0.3),
        0.97,
    );
    hill(
        sheet,
        &[(-0.1, 1.02), (0.3, 0.965), (0.7, 0.99), (1.1, 0.95)],
        mix(grass, deep, 0.5),
        deep,
    );
    let mut chance = Chance::new(3);
    for _ in 0..90 {
        let (x, y) = (chance.one() * w, h * chance.range(0.86, 0.995));
        let color = *chance.pick(&[hex(0xfff6b0), hex(0xffffff), hex(0xff9fb2)]);
        sheet.circle(
            x,
            y,
            h * 0.0035,
            &Ink::plain(mix(color, deep, if ask.is_light { 0.0 } else { 0.5 }), 1.0),
        );
    }
}

pub fn stars(sheet: &mut Sheet, count: usize, down: f32, seed: u64) {
    let (w, h) = sheet.size();
    let mut chance = Chance::new(seed);
    for _ in 0..count {
        let r = h * (0.0006 + 0.0016 * chance.one().powi(4));
        let (x, y) = (chance.one() * w, chance.one() * h * down);
        sheet.circle(x, y, r, &Ink::plain([1.0; 3], chance.range(0.3, 1.0)));
    }
}

fn sky_whale(sheet: &mut Sheet, ask: &Ask) {
    let (w, h) = sheet.size();
    let [sky, low, body, white] = [0, 1, 2, 3].map(|i| ask.color(i));
    sheet.shade(|x, y| {
        mix(
            sky,
            low,
            smooth(
                0.0,
                1.0,
                y / h + (soft(x / h * 2.0, y / h * 2.0, 2) - 0.5) * 0.2,
            ),
        )
    });
    if !ask.is_light {
        stars(sheet, 420, 0.9, 7);
    }
    for (x, y, size) in [(0.10, 0.28, 0.07), (0.90, 0.20, 0.09), (0.70, 0.12, 0.05)] {
        puff(
            sheet,
            w * x,
            h * y,
            h * size,
            white,
            mix(white, low, 0.5),
            0.75,
        );
    }
    let size = h * 0.30;
    let (cx, cy) = (w * 0.47, h * 0.47);
    let go = |x: f32, y: f32| (cx + x * size, cy + y * size);
    // From the nose along the back to the tail, and below
    let back = [
        (-1.55, 0.02),
        (-1.30, -0.42),
        (-0.55, -0.62),
        (0.30, -0.44),
        (1.00, -0.12),
        (1.50, -0.28),
        (1.58, -0.18),
        (1.10, 0.14),
        (0.40, 0.42),
        (-0.45, 0.58),
        (-1.20, 0.46),
    ];
    let back = back.map(|(x, y)| go(x, y));
    let tail = [
        (1.38, -0.20),
        (1.50, -0.62),
        (1.98, -0.86),
        (1.84, -0.42),
        (1.68, -0.24),
        (2.02, -0.10),
        (2.16, 0.24),
        (1.66, 0.06),
    ]
    .map(|(x, y)| go(x, y));
    let fin = [
        (-0.50, 0.32),
        (-0.30, 0.50),
        (0.02, 1.04),
        (-0.34, 1.00),
        (-0.72, 0.56),
    ]
    .map(|(x, y)| go(x, y));
    let deep = scale(body, 0.72);
    if let Some(path) = curve(&tail, true) {
        sheet.fill(&path, &Ink::plain(mix(body, deep, 0.4), 1.0));
    }
    if let Some(path) = curve(&back, true) {
        shadow(sheet, &path, h * 0.02, 0.15);
        let all = [
            (0.0, add(body, [1.0; 3], 0.10), 1.0),
            (0.55, body, 1.0),
            (1.0, deep, 1.0),
        ];
        sheet.fill(&path, &Ink::linear(go(0.0, -0.6), go(0.0, 0.6), &all));
    }
    let belly = [
        (-1.50, 0.10),
        (-1.05, 0.20),
        (-0.40, 0.26),
        (0.30, 0.20),
        (0.72, 0.18),
        (0.30, 0.42),
        (-0.45, 0.57),
        (-1.18, 0.45),
    ]
    .map(|(x, y)| go(x, y));
    if let Some(path) = curve(&belly, true) {
        sheet.fill(&path, &Ink::plain(mix(white, body, 0.12), 1.0));
    }
    for i in 0..6 {
        let t = i as f32 / 6.0;
        let line = [
            go(-1.38 + t * 0.2, 0.17 + t * 0.06),
            go(-0.7, 0.27 + t * 0.26),
            go(0.10 - t * 0.2, 0.27 + t * 0.22),
        ];
        if let Some(path) = curve(&line, false) {
            sheet.stroke(&path, &Ink::plain(body, 0.45), h * 0.0022);
        }
    }
    if let Some(path) = curve(&fin, true) {
        sheet.fill(&path, &Ink::plain(deep, 1.0));
    }
    let (ex, ey) = go(-1.06, 0.02);
    sheet.circle(ex, ey, size * 0.055, &Ink::plain(hex(0x12182a), 1.0));
    sheet.circle(
        ex - size * 0.015,
        ey - size * 0.018,
        size * 0.018,
        &Ink::plain([1.0; 3], 1.0),
    );
    if let Some(path) = curve(&[go(-1.49, 0.09), go(-1.25, 0.16), go(-0.98, 0.14)], false) {
        sheet.stroke(&path, &Ink::plain(hex(0x12182a), 0.65), h * 0.003);
    }
    // A house on its back, with smoke instead of a spout
    let (hx, hy) = go(-0.42, -0.60);
    let s = size * 0.19;
    sheet.rect(
        hx - s,
        hy - s * 1.1,
        s * 2.0,
        s * 1.3,
        &Ink::plain(hex(0xf7efe0), 1.0),
    );
    sheet.rect(
        hx + s * 0.45,
        hy - s * 2.2,
        s * 0.30,
        s * 0.9,
        &Ink::plain(hex(0x9b4a3a), 1.0),
    );
    if let Some(path) = polygon(&[
        (hx - s * 1.3, hy - s * 1.05),
        (hx, hy - s * 2.2),
        (hx + s * 1.3, hy - s * 1.05),
    ]) {
        sheet.fill(&path, &Ink::plain(hex(0xc65a45), 1.0));
    }
    let window = if ask.is_light {
        hex(0x7fa6c9)
    } else {
        hex(0xffdf80)
    };
    sheet.rect(
        hx - s * 0.66,
        hy - s * 0.75,
        s * 0.5,
        s * 0.5,
        &Ink::plain(window, 1.0),
    );
    sheet.rect(
        hx + s * 0.15,
        hy - s * 0.75,
        s * 0.45,
        s * 0.95,
        &Ink::plain(hex(0x7b4a3a), 1.0),
    );
    for i in 0..5 {
        let t = i as f32;
        sheet.circle(
            hx + s * (0.6 + t * 0.42 + 0.1 * t * t),
            hy - s * (2.5 + t * 0.55),
            s * (0.16 + t * 0.10),
            &Ink::plain(white, 0.75 - t * 0.12),
        );
    }
    for (x, y, size, alpha) in [
        (0.02, 0.92, 0.20, 0.9),
        (0.30, 1.02, 0.22, 1.0),
        (0.62, 0.95, 0.24, 0.95),
        (0.98, 0.98, 0.24, 1.0),
        (0.80, 0.78, 0.07, 0.7),
        (0.22, 0.76, 0.05, 0.6),
    ] {
        puff(
            sheet,
            w * x,
            h * y,
            h * size,
            white,
            mix(white, low, 0.55),
            alpha,
        );
    }
}

fn sunset_drive(sheet: &mut Sheet, ask: &Ask) {
    let (w, h) = sheet.size();
    let [night, pink, sun, line] = [0, 1, 2, 3].map(|i| ask.color(i));
    let horizon = h * 0.60;
    let r = h * 0.27;
    let (sx, sy) = (w / 2.0, horizon - h * 0.13);
    sheet.shade(|x, y| {
        sunset(
            x,
            y,
            (w, h),
            (sx, sy, r),
            horizon,
            0.0,
            [night, pink, sun, line],
        )
    });
}

/// The sun above a street that never ends. The saver has the same, and moves it.
pub fn sunset(
    x: f32,
    y: f32,
    (w, h): (f32, f32),
    (sx, sy, r): (f32, f32, f32),
    horizon: f32,
    moved: f32,
    [night, pink, sun, line]: [Color; 4],
) -> Color {
    let u = (x - w / 2.0) / h;
    if y < horizon {
        let t = y / horizon;
        let mut color = mix(night, mix(pink, night, 0.25), t.powf(2.6));
        let star = at((x / h * 400.0) as i32, (y / h * 400.0) as i32, 5);
        color = add(color, [1.0; 3], smooth(0.998, 1.0, star) * (1.0 - t));
        let far = (x - sx).hypot(y - sy);
        color = add(color, pink, (-(far - r).max(0.0) / h * 9.0).exp() * 0.28);
        let down = (y - sy + r) / (2.0 * r);
        let slit = (down * 15.0).fract();
        let is_open = down > 0.45 && slit < (down - 0.42) * 0.85;
        if !is_open {
            color = mix(
                color,
                mix(sun, pink, smooth(0.15, 0.95, down)),
                smooth(r + 1.0, r - 1.0, far),
            );
        }
        // Mountains with lines
        let top = horizon
            - h * (0.015 + 0.24 * rough(u * 2.6 + 20.0, 1.0, 4, 6) * smooth(0.26, 0.85, u.abs()));
        if y > top {
            let edge = smooth(2.2, 0.6, (y - top) / h * 800.0);
            let mesh = ((u * 34.0 + y / h * 30.0).fract() - 0.5)
                .abs()
                .min(((u * 34.0 - y / h * 30.0).fract() - 0.5).abs());
            let own = mix(scale(night, 0.7), pink, smooth(0.06, 0.02, mesh) * 0.35);
            color = mix(own, line, edge);
        }
        return color;
    }
    // The ground: how far away it is there
    let down = (y - horizon) / h;
    let far = 0.10 / down.max(1e-4);
    let side = u * far * 10.0;
    let wide = far * 10.0 / h;
    let near = |v: f32, wide: f32| {
        let off = ((v + 0.5).rem_euclid(1.0) - 0.5).abs();
        smooth(0.028 + wide, 0.012, off)
    };
    let lines = near(side, wide).max(near(far * 2.4 + moved, far * far * 24.0 / h));
    let back = mix(scale(night, 0.55), scale(pink, 0.35), (-down * 9.0).exp());
    let fog = (-far * 0.13).exp();
    let mut color = mix(back, line, lines * fog * 0.95);
    let shine = (-(u / 0.24).powi(2)).exp() * (-down * 4.0).exp();
    color = add(color, pink, shine * 0.35);
    add(color, mix(pink, [1.0; 3], 0.5), (-down * 120.0).exp() * 0.8)
}

/// A city of few pixels, where somebody is still awake
fn night_shift(sheet: &mut Sheet, ask: &Ask) {
    let (w, h) = sheet.size();
    let dot = (h / 216.0).max(1.0);
    let rows = (h / dot).ceil() as i32;
    let [night, low, lamp] = [0, 1, 2].map(|i| ask.color(i));
    sheet.shade(|x, y| {
        let (x, y) = ((x / dot) as i32, (y / dot) as i32);
        let t = y as f32 / rows as f32;
        // Steps, with the pixels between them mixed
        let steps = 7.0;
        let level = t * steps;
        let rest = level.fract();
        let is_next = rest > [0.2, 0.7, 0.9, 0.45][((x % 2) + (y % 2) * 2) as usize];
        let color = mix(night, low, (level.floor() + f32::from(is_next)) / steps);
        if at(x, y, 3) > 0.9975 && t < 0.6 {
            return mix(color, [1.0; 3], 0.4 + 0.6 * at(y, x, 4));
        }
        // The moon, with some craters
        let (dx, dy) = (x as f32 - w / dot * 0.78, y as f32 - 42.0);
        if dx.hypot(dy) < 15.5 {
            let crater = [
                (-5.0, -3.0, 3.2),
                (4.0, 5.0, 4.0),
                (6.0, -6.0, 2.0),
                (-3.0, 8.0, 2.2),
            ];
            let is_in = crater.iter().any(|(a, b, r)| (dx - a).hypot(dy - b) < *r);
            return if is_in { hex(0xd8d2b8) } else { hex(0xf6f1dc) };
        }
        color
    });
    let px = |sheet: &mut Sheet, x: i32, y: i32, w: i32, h: i32, color: Color| {
        sheet.rect(
            x as f32 * dot,
            y as f32 * dot,
            w as f32 * dot,
            h as f32 * dot,
            &Ink::plain(color, 1.0).sharp(),
        );
    };
    let columns = (w / dot) as i32;
    let mut chance = Chance::new(19);
    for layer in 0..3 {
        let wall = mix(low, scale(night, 0.45), 0.35 + 0.32 * layer as f32);
        let mut x = -chance.range(0.0, 12.0) as i32;
        while x < columns {
            let wide = 14 + chance.below(18) as i32;
            let tall = [95, 78, 48][layer] + chance.below([62, 44, 30][layer]) as i32;
            let top = rows - tall;
            px(sheet, x, top, wide, tall, wall);
            match chance.below(5) {
                0 => {
                    px(sheet, x + wide / 2, top - 9, 1, 9, wall);
                    px(sheet, x + wide / 2, top - 10, 1, 1, hex(0xff4a4a));
                }
                1 => px(sheet, x + 3, top - 4, wide - 6, 4, wall),
                2 => {
                    // A tank for water
                    px(sheet, x + 4, top - 8, 7, 6, scale(wall, 0.85));
                    px(sheet, x + 5, top - 2, 1, 2, wall);
                    px(sheet, x + 9, top - 2, 1, 2, wall);
                }
                _ => {}
            }
            let often = [0.10, 0.20, 0.30][layer];
            let mut wy = top + 4;
            while wy < rows - 4 {
                let mut wx = x + 3;
                while wx < x + wide - 3 {
                    let color = match chance.one() {
                        r if r < often => mix(lamp, hex(0xff9d4d), chance.one() * 0.6),
                        r if r < often + 0.02 => hex(0x8fd8ff),
                        _ => scale(wall, 0.78),
                    };
                    px(sheet, wx, wy, 2, 3, color);
                    wx += 4;
                }
                wy += 6;
            }
            x += wide + chance.below(4) as i32;
        }
    }
    // A cat on a roof
    let (x, y) = (columns / 4, rows - 40);
    px(sheet, x - 14, y + 11, 44, 40, scale(night, 0.35));
    for (row, line) in [
        "#...#.........",
        "##.##.........",
        "#####.........",
        "#o#o#.........",
        "#####........#",
        ".######.....#.",
        ".########...#.",
        ".#########..#.",
        ".#########.#..",
        ".##########...",
        ".##.##.###....",
    ]
    .iter()
    .enumerate()
    {
        for (i, c) in line.bytes().enumerate() {
            match c {
                b'#' => px(sheet, x + i as i32, y + row as i32, 1, 1, hex(0x05060f)),
                b'o' => px(sheet, x + i as i32, y + row as i32, 1, 1, hex(0xa8ff7a)),
                _ => {}
            }
        }
    }
}

/// A brush and a scribble, as on cups of the nineties
fn paper_cup(sheet: &mut Sheet, ask: &Ask) {
    let (w, h) = sheet.size();
    let [back, teal, violet] = [0, 1, 2].map(|i| ask.color(i));
    sheet.shade(|x, y| scale(back, 1.0 - 0.03 * rough(x / h * 30.0, y / h * 30.0, 3, 2)));
    let mut chance = Chance::new(7);
    // Bristles that go the same way, each a bit different
    let way = |t: f32| {
        (
            w * (-0.05 + 1.1 * t),
            h * (0.60 - 0.16 * (t * 5.2 + 0.4).sin() - 0.13 * t),
        )
    };
    for _ in 0..240 {
        let off = (chance.one() + chance.one() - 1.0) * h * 0.165;
        let (from, to) = (chance.one() * 0.10, 0.90 + chance.one() * 0.14);
        let points: Vec<_> = (0..=16)
            .map(|i| {
                let t = from + (to - from) * i as f32 / 16.0;
                let (x, y) = way(t);
                let thick = 0.35 + 0.65 * (t * PI).sin();
                (x + off * 0.35, y + off * thick)
            })
            .collect();
        if let Some(path) = curve(&points, false) {
            let color = mix(
                teal,
                if chance.is(0.3) {
                    [1.0; 3]
                } else {
                    scale(teal, 0.6)
                },
                chance.one() * 0.35,
            );
            sheet.stroke(
                &path,
                &Ink::plain(color, chance.range(0.35, 0.9)),
                h * chance.range(0.001, 0.010),
            );
        }
    }
    let count = 26;
    let points: Vec<_> = (0..count)
        .map(|i| {
            let t = i as f32 / (count - 1) as f32;
            let (x, y) = way(0.10 + t * 0.80);
            let high = h * (0.085 + 0.05 * (t * PI).sin());
            (
                x + h * 0.02,
                y - h * 0.02 + if i % 2 == 0 { -high } else { high },
            )
        })
        .collect();
    if let Some(path) = curve(&points, false) {
        for i in 0..7 {
            let all = put(h * 0.0022 * i as f32, h * 0.0014 * i as f32, 0.0, 1.0);
            if let Some(path) = path.clone().transform(all) {
                sheet.stroke(&path, &Ink::plain(violet, 0.5), h * 0.0065);
            }
        }
    }
}

fn memphis(sheet: &mut Sheet, ask: &Ask) {
    let (w, h) = sheet.size();
    sheet.clear(ask.color(0));
    let line = ask.color(1);
    let mut chance = Chance::new(23);
    let mut placed: Vec<(f32, f32, f32)> = Vec::new();
    for i in 0..2600 {
        let large = if i < 120 {
            0.13
        } else if i < 700 {
            0.075
        } else {
            0.036
        };
        let r = h * large * chance.range(0.7, 1.15);
        let (x, y) = (chance.one() * w, chance.one() * h);
        if placed
            .iter()
            .any(|p| (p.0 - x).hypot(p.1 - y) < (p.2 + r) * 1.06)
        {
            continue;
        }
        placed.push((x, y, r));
        let color = ask.color(2 + chance.below(4));
        let (ink, edge, turn) = (
            Ink::plain(color, 1.0),
            Ink::plain(line, 1.0),
            chance.one() * TAU,
        );
        let (sin, cos) = turn.sin_cos();
        let go = |a: f32, b: f32| (x + (a * cos - b * sin) * r, y + (a * sin + b * cos) * r);
        let thick = h * 0.005;
        let off = put(h * 0.010, h * 0.010, 0.0, 1.0);
        match chance.below(if large < 0.05 { 3 } else { 7 }) {
            0 => {
                for k in -1..=1 {
                    let (a, b) = go(k as f32 * 0.55, 0.0);
                    sheet.circle(a, b, r * 0.18, &edge);
                }
            }
            1 => {
                sheet.line(go(-0.6, 0.0), go(0.6, 0.0), thick * 1.6, &ink);
                sheet.line(go(0.0, -0.6), go(0.0, 0.6), thick * 1.6, &ink);
            }
            2 => {
                let all: Vec<_> = (0..9)
                    .map(|k| {
                        go(
                            -0.9 + k as f32 * 0.225,
                            if k % 2 == 0 { -0.22 } else { 0.22 },
                        )
                    })
                    .collect();
                if let Some(path) = open(&all) {
                    sheet.stroke(&path, &edge, thick * 1.5);
                }
            }
            3 => {
                let all = [go(-0.8, 0.6), go(0.0, -0.85), go(0.8, 0.6)];
                if let Some(path) = polygon(&all) {
                    sheet.place(&path, &edge, off);
                    sheet.fill(&path, &ink);
                }
            }
            4 => {
                sheet.circle(x + h * 0.010, y + h * 0.010, r * 0.78, &edge);
                sheet.circle(x, y, r * 0.78, &ink);
                for a in -3i32..=3 {
                    for b in -3i32..=3 {
                        let (px, py) = go(a as f32 * 0.24, b as f32 * 0.24);
                        if (px - x).hypot(py - y) < r * 0.66 {
                            sheet.circle(px, py, r * 0.045, &edge);
                        }
                    }
                }
            }
            5 => {
                // A half circle with stripes
                let all: Vec<_> = (0..=24)
                    .map(|k| {
                        let a = k as f32 / 24.0 * PI;
                        go(a.cos() * 0.85, a.sin() * 0.85 - 0.35)
                    })
                    .collect();
                if let Some(path) = polygon(&all) {
                    sheet.fill(&path, &ink);
                }
                for k in 1..5 {
                    let b = k as f32 * 0.17 - 0.35;
                    let wide = (0.85f32.powi(2) - (b + 0.35).powi(2)).max(0.0).sqrt();
                    sheet.line(go(-wide, b), go(wide, b), thick * 0.8, &edge);
                }
            }
            _ => {
                let all: Vec<_> = (0..40)
                    .map(|k| {
                        let t = k as f32 / 39.0;
                        go(-0.9 + 1.8 * t, (t * TAU * 2.5).sin() * 0.25)
                    })
                    .collect();
                if let Some(path) = curve(&all, false) {
                    sheet.stroke(&path, &ink, r * 0.22);
                }
            }
        }
    }
}

fn duck(sheet: &mut Sheet, x: f32, y: f32, size: f32, is_left: bool, [yellow, orange]: [Color; 2]) {
    let side = if is_left { -1.0 } else { 1.0 };
    let go = |a: f32, b: f32| (x + a * size * side, y + b * size);
    let deep = mix(yellow, orange, 0.45);
    let beak = [
        go(0.78, -0.80),
        go(1.18, -0.72),
        go(1.20, -0.58),
        go(0.76, -0.52),
    ];
    if let Some(path) = curve(&beak, true) {
        sheet.fill(&path, &Ink::plain(orange, 1.0));
    }
    let body = [
        (-1.12, -0.34),
        (-0.80, 0.34),
        (-0.10, 0.60),
        (0.62, 0.42),
        (0.86, -0.10),
        (0.30, -0.36),
        (-0.45, -0.10),
        (-0.92, -0.18),
    ];
    if let Some(path) = curve(&body.map(|(a, b)| go(a, b)), true) {
        sheet.fill(
            &path,
            &Ink::linear(
                go(0.0, -0.4),
                go(0.0, 0.65),
                &[(0.0, yellow, 1.0), (1.0, deep, 1.0)],
            ),
        );
    }
    let (hx, hy) = go(0.42, -0.72);
    let head = [(0.0, mix(yellow, [1.0; 3], 0.35), 1.0), (1.0, yellow, 1.0)];
    sheet.circle(
        hx,
        hy,
        size * 0.50,
        &Ink::radial((hx - size * 0.1, hy - size * 0.2), size * 0.6, &head),
    );
    let wing = [
        (-0.62, -0.02),
        (-0.30, 0.30),
        (0.22, 0.24),
        (0.30, -0.02),
        (-0.15, 0.02),
    ];
    if let Some(path) = curve(&wing.map(|(a, b)| go(a, b)), true) {
        sheet.fill(&path, &Ink::plain(deep, 0.75));
    }
    let (ex, ey) = go(0.58, -0.82);
    sheet.circle(ex, ey, size * 0.075, &Ink::plain(hex(0x1c1c1c), 1.0));
    sheet.circle(
        ex - size * 0.02,
        ey - size * 0.025,
        size * 0.025,
        &Ink::plain([1.0; 3], 1.0),
    );
}

fn bath_time(sheet: &mut Sheet, ask: &Ask) {
    let (w, h) = sheet.size();
    let [water, deep, yellow, orange] = [0, 1, 2, 3].map(|i| ask.color(i));
    sheet.shade(|x, y| {
        let (u, v) = (x / h * 5.0, y / h * 6.5);
        let wx = soft(u, v, 1) * 1.8;
        let wave = (soft(u + wx, v - wx, 3) - 0.5).abs();
        let base = mix(water, deep, y / h);
        add(base, [1.0; 3], (1.0 - wave * 7.0).max(0.0).powi(2) * 0.16)
    });
    let mut chance = Chance::new(31);
    let mut all: Vec<(f32, f32, f32)> = Vec::new();
    for i in 0..400 {
        let y = chance.range(0.10, 0.96);
        let r = h * (0.030 + 0.060 * y) * if i == 0 { 1.5 } else { 1.0 };
        let (x, y) = (chance.one() * w, y * h);
        if all
            .iter()
            .all(|p| (p.0 - x).hypot((p.1 - y) * 1.3) > (p.2 + r) * 1.55)
        {
            all.push((x, y, r));
        }
    }
    all.sort_by(|a, b| a.1.total_cmp(&b.1));
    for (i, (x, y, r)) in all.into_iter().enumerate() {
        for ring in 1..4 {
            let wide = r * (1.05 + 0.32 * ring as f32);
            if let Some(path) = PathBuilder::from_circle(0.0, 0.0, wide) {
                let path = path.transform(put(x, y + r * 0.42, 0.0, 1.0).pre_scale(1.0, 0.34));
                path.iter().for_each(|p| {
                    sheet.stroke(
                        p,
                        &Ink::plain([1.0; 3], 0.42 - 0.11 * ring as f32),
                        r * 0.045,
                    )
                });
            }
        }
        duck(sheet, x, y, r, at(i as i32, 3, 9) < 0.5, [yellow, orange]);
        if i == 6 {
            // One has a hat.
            let side = if at(i as i32, 3, 9) < 0.5 { -1.0 } else { 1.0 };
            let (hx, hy) = (x + 0.40 * r * side, y - 1.12 * r);
            sheet.rect(
                hx - r * 0.48,
                hy - r * 0.02,
                r * 0.96,
                r * 0.11,
                &Ink::plain(hex(0x1d2033), 1.0),
            );
            sheet.rect(
                hx - r * 0.30,
                hy - r * 0.62,
                r * 0.60,
                r * 0.62,
                &Ink::plain(hex(0x1d2033), 1.0),
            );
            sheet.rect(
                hx - r * 0.30,
                hy - r * 0.16,
                r * 0.60,
                r * 0.12,
                &Ink::plain(hex(0xd0353f), 1.0),
            );
        }
    }
}

/// A constellation that nobody has in their books
fn cat_stars(sheet: &mut Sheet, ask: &Ask) {
    let (w, h) = sheet.size();
    let [night, low, light] = [0, 1, 2].map(|i| ask.color(i));
    sheet.shade(|x, y| {
        let (u, v) = (x / h, y / h);
        let band = (-((v - 0.95 + u * 0.42) * 3.4).powi(2)).exp();
        let dust = rough(u * 3.0, v * 3.0, 6, 5);
        add(
            mix(night, low, v * 0.9),
            hex(0x8a7fd0),
            band * smooth(0.35, 0.8, dust) * 0.45,
        )
    });
    stars(sheet, 1100, 1.0, 2);
    let size = h * 0.30;
    let (cx, cy) = (w * 0.5, h * 0.50);
    let points: Vec<_> = [
        // Ears, head, back, tail, paws
        (-1.20, -1.00),
        (-1.05, -0.62),
        (-0.72, -0.60),
        (-0.52, -0.96),
        (-0.45, -0.38),
        (-0.78, -0.08),
        (-1.20, -0.30),
        (0.10, -0.30),
        (0.72, -0.08),
        (0.98, 0.42),
        (1.50, 0.34),
        (1.72, -0.16),
        (1.52, -0.52),
        (0.72, 0.92),
        (0.30, 0.94),
        (-0.42, 0.92),
        (-0.72, 0.92),
        (-0.62, 0.30),
    ]
    .iter()
    .map(|(x, y)| (cx + x * size, cy + y * size))
    .collect();
    let lines = [
        (0, 1),
        (1, 2),
        (2, 3),
        (3, 4),
        (4, 5),
        (5, 6),
        (6, 0),
        (4, 7),
        (7, 8),
        (8, 9),
        (9, 10),
        (10, 11),
        (11, 12),
        (9, 13),
        (13, 14),
        (14, 17),
        (17, 15),
        (15, 16),
        (16, 17),
        (17, 5),
    ];
    for (a, b) in lines {
        sheet.line(points[a], points[b], h * 0.0016, &Ink::plain(light, 0.42));
    }
    let mut chance = Chance::new(11);
    for (x, y) in &points {
        let r = h * chance.range(0.0035, 0.0065);
        sheet.glow(*x, *y, r * 8.0, light, 0.55);
        sheet.circle(*x, *y, r, &Ink::plain(mix(light, [1.0; 3], 0.6), 1.0));
    }
    // It looks at a ball of wool.
    let (x, y) = (cx - size * 2.1, cy + size * 0.72);
    for i in 0..9 {
        if let Some(path) = PathBuilder::from_circle(0.0, 0.0, size * 0.20) {
            let path = path
                .transform(put(x, y, i as f32 * 0.7, 1.0).pre_scale(1.0, 0.15 + 0.1 * i as f32));
            path.iter()
                .for_each(|p| sheet.stroke(p, &Ink::plain(light, 0.38), h * 0.0014));
        }
    }
    if let Some(path) = text::centered("Felis minor", Font::Script, h * 0.05)
        .and_then(|p| p.transform(put(cx, h * 0.90, 0.0, 1.0)))
    {
        sheet.fill(&path, &Ink::plain(light, 0.6));
    }
}

fn teapot(sheet: &mut Sheet, ask: &Ask) {
    let (w, h) = sheet.size();
    let [night, china, mars] = [0, 1, 2].map(|i| ask.color(i));
    let (mx, my, mr) = (w * 0.06, h * 1.12, h * 0.62);
    sheet.shade(|x, y| {
        let star = at((x / h * 450.0) as i32, (y / h * 450.0) as i32, 8);
        let color = add(night, [1.0; 3], smooth(0.9972, 1.0, star) * 0.85);
        let (dx, dy) = ((x - mx) / mr, (y - my) / mr);
        let far = dx.hypot(dy);
        let air = add(color, mars, (-(far - 1.0).max(0.0) * 26.0).exp() * 0.35);
        if far > 1.005 {
            return air;
        }
        let z = (1.0 - far * far).max(0.0).sqrt();
        let land = rough(dx * 3.0 + 5.0, dy * 5.0 + z, 6, 4);
        let base = mix(mars, scale(mars, 0.45), smooth(0.4, 0.7, land));
        let lit = (dx * 0.25 - dy * 0.75 + z * 0.55).max(0.0);
        mix(air, scale(base, lit * 1.15), smooth(1.003, 0.997, far))
    });
    let size = h * 0.19;
    let to = put(w * 0.60, h * 0.42, -0.24, size);
    let mut part = |points: &[(f32, f32)], ink: Ink, thick: f32| {
        let path = if thick > 0.0 {
            curve(points, false)
        } else {
            curve(points, true)
        };
        let Some(path) = path.and_then(|p| p.transform(to)) else {
            return;
        };
        match thick > 0.0 {
            true => sheet.stroke(&path, &ink, thick * size),
            false => sheet.fill(&path, &ink),
        }
    };
    let at_place = |x: f32, y: f32| {
        let mut p = [tiny_skia::Point::from_xy(x, y)];
        to.map_points(&mut p);
        (p[0].x, p[0].y)
    };
    let shade = [
        (0.0, [1.0; 3], 1.0),
        (0.45, china, 1.0),
        (1.0, scale(china, 0.22), 1.0),
    ];
    let ink = || Ink::radial(at_place(0.25, -0.55), size * 2.0, &shade);
    // The handle and the spout, and then what is in front of them
    part(
        &[(-0.90, -0.42), (-1.48, -0.50), (-1.52, 0.10), (-0.86, 0.30)],
        ink(),
        0.17,
    );
    part(
        &[
            (0.70, 0.35),
            (1.20, 0.22),
            (1.32, -0.36),
            (1.72, -0.62),
            (1.50, -0.70),
            (1.08, -0.52),
            (0.86, -0.10),
        ],
        ink(),
        0.0,
    );
    part(
        &[
            (-0.62, -0.62),
            (-1.02, 0.0),
            (-0.86, 0.55),
            (-0.40, 0.80),
            (0.40, 0.80),
            (0.86, 0.55),
            (1.02, 0.0),
            (0.62, -0.62),
            (0.0, -0.70),
        ],
        ink(),
        0.0,
    );
    part(
        &[
            (-0.66, -0.62),
            (-0.40, -0.88),
            (0.0, -0.95),
            (0.40, -0.88),
            (0.66, -0.62),
            (0.0, -0.56),
        ],
        ink(),
        0.0,
    );
    let (x, y) = at_place(0.0, -1.06);
    sheet.circle(x, y, size * 0.13, &ink());
    for i in 0..5 {
        let (x, y) = at_place(
            -0.60 + i as f32 * 0.30,
            0.12 + 0.06 * (i as f32 - 2.0).powi(2) * -0.5,
        );
        for k in 0..5 {
            let a = k as f32 / 5.0 * TAU;
            sheet.circle(
                x + a.cos() * size * 0.06,
                y + a.sin() * size * 0.06,
                size * 0.042,
                &Ink::plain(hex(0x3b62b0), 0.85),
            );
        }
        sheet.circle(x, y, size * 0.03, &Ink::plain(hex(0xf0c040), 1.0));
    }
    // Drops of tea, which stay round there
    for i in 0..6 {
        let t = i as f32;
        let (x, y) = at_place(1.85 + t * 0.20, -0.80 - t * 0.10 + 0.07 * (t * 2.0).sin());
        sheet.circle(
            x,
            y,
            size * (0.085 - t * 0.009),
            &Ink::radial(
                (x - size * 0.02, y - size * 0.03),
                size * 0.1,
                &[(0.0, hex(0xf0b060), 1.0), (1.0, hex(0x7a3c10), 1.0)],
            ),
        );
    }
}

/// A screen that one has seen before, but this time nothing is wrong.
fn calm_screen(sheet: &mut Sheet, ask: &Ask) {
    let (w, h) = sheet.size();
    sheet.clear(ask.color(0));
    let ink = Ink::plain(ask.color(1), 1.0);
    let size = (h / 27.0).min(w / 46.0);
    let all = [
        "",
        "",
        "No exception has occurred at 0028:C0FFEE15.",
        "All of your applications are fine.",
        "",
        "*  Press any key to go on as before.",
        "*  Press CTRL+ALT+DEL to take a short walk.",
        "   You will not lose anything.",
        "",
        "Press any key to smile _",
    ];
    let left = w / 2.0 - size * 12.9;
    let top = h / 2.0 - size * all.len() as f32 * 0.78;
    let title = text::line(" BYO/OS ", Font::Mono);
    let wide = title.1 * size;
    sheet.rect(
        w / 2.0 - wide / 2.0,
        top - size * 0.9,
        wide,
        size * 1.25,
        &ink,
    );
    if let Some(path) = title
        .0
        .and_then(|p| p.transform(put(w / 2.0 - wide / 2.0, top, 0.0, size)))
    {
        sheet.fill(&path, &Ink::plain(ask.color(0), 1.0));
    }
    for (i, line) in all.iter().enumerate() {
        let y = top + size * 1.5 * i as f32;
        let (path, wide) = text::line(line, Font::Mono);
        let x = if i == all.len() - 1 {
            w / 2.0 - wide * size / 2.0
        } else {
            left
        };
        if let Some(path) = path.and_then(|p| p.transform(put(x, y, 0.0, size))) {
            sheet.fill(&path, &ink);
        }
    }
}

fn paper_planes(sheet: &mut Sheet, ask: &Ask) {
    let (w, h) = sheet.size();
    let [sky, low, white, shade] = [0, 1, 2, 3].map(|i| ask.color(i));
    sheet.shade(|_, y| mix(sky, low, y / h));
    for (x, y, size) in [
        (0.12, 0.80, 0.13),
        (0.85, 0.88, 0.16),
        (0.92, 0.22, 0.06),
        (0.42, 0.92, 0.10),
    ] {
        puff(
            sheet,
            w * x,
            h * y,
            h * size,
            white,
            mix(white, sky, 0.5),
            0.55,
        );
    }
    for (x, y, size, turn, loops) in [
        (0.66, 0.34, 0.11, -0.42, true),
        (0.30, 0.56, 0.065, -0.25, false),
        (0.84, 0.64, 0.05, -0.55, false),
        (0.20, 0.22, 0.04, -0.15, false),
    ] {
        let (x, y, size) = (w * x, h * y, h * size);
        // Where it came from, as dots
        let count = if loops { 64 } else { 22 };
        for i in 1..count {
            let t = i as f32 / 22.0;
            let (mut a, mut b) = (-1.0 - t * 2.0, 0.28 * (t * 3.0).sin());
            if loops && (1.0..2.0).contains(&t) {
                let c = (t - 1.0) * TAU;
                (a, b) = (
                    -3.0 - 1.0 * (t - 1.0) - c.sin() * 0.95,
                    0.04 - 0.95 * (1.0 - c.cos()),
                );
            } else if loops && t >= 2.0 {
                (a, b) = (-4.0 - (t - 2.0) * 2.4, 0.04 + 0.4 * ((t - 2.0) * 2.0).sin());
            }
            let (sin, cos) = (turn * 0.5f32).sin_cos();
            sheet.circle(
                x + (a * cos - b * sin) * size,
                y + (a * sin + b * cos) * size,
                size * 0.028,
                &Ink::plain(shade, 0.8),
            );
        }
        let to = put(x, y, turn, size);
        for (points, color) in [
            (vec![(1.15, 0.0), (-1.0, -0.62), (-0.62, -0.05)], white),
            (
                vec![(1.15, 0.0), (-0.62, -0.05), (-0.70, 0.55), (-0.30, 0.10)],
                mix(shade, [0.0; 3], 0.18),
            ),
            (
                vec![(1.15, 0.0), (-0.36, 0.08), (-0.88, 0.42)],
                mix(white, shade, 0.45),
            ),
        ] {
            if let Some(path) = polygon(&points) {
                sheet.place(&path, &Ink::plain(color, 1.0), to);
            }
        }
    }
}

fn dino(sheet: &mut Sheet, ask: &Ask) {
    let (w, h) = sheet.size();
    let dot = (h / 200.0).max(1.0).floor();
    let [back, ink, soft] = [0, 1, 2].map(|i| ask.color(i));
    sheet.clear(back);
    let ground = (h * 0.66 / dot).floor() * dot;
    let mut art = |x: f32, y: f32, size: f32, rows: &[&str], color: Color| {
        for (k, row) in rows.iter().enumerate() {
            let y = y - (rows.len() - k) as f32 * dot * size;
            for (i, c) in row.bytes().enumerate() {
                if c == b'#' {
                    sheet.rect(
                        (x / dot).floor() * dot + i as f32 * dot * size,
                        y,
                        dot * size,
                        dot * size,
                        &Ink::plain(color, 1.0).sharp(),
                    );
                }
            }
        }
    };
    // An animal of our own, which has heard that there is no network
    art(
        w * 0.24,
        ground + dot,
        2.0,
        &[
            "...........######.",
            "..........########",
            "..........#.######",
            "..........########",
            "..........########",
            "..........####....",
            "#........#######..",
            "#.......#####.....",
            "##.....######.....",
            "###..#########....",
            "############.#....",
            "############......",
            ".##########.......",
            "..#########.......",
            "...#######........",
            "....##.##.........",
            "....#...#.........",
            "....##..##........",
        ],
        ink,
    );
    let cactus = [
        "....##....",
        "....##..#.",
        "#...##.##.",
        "##..##.##.",
        "##..##.##.",
        "##..#####.",
        "#######...",
        ".#####....",
        "....##....",
        "....##....",
        "....##....",
        "....##....",
    ];
    art(w * 0.58, ground + dot, 2.0, &cactus, ink);
    art(w * 0.615, ground + dot, 1.0, &cactus, ink);
    art(w * 0.86, ground + dot, 1.0, &cactus, ink);
    let cloud = [
        "......#####.........",
        "....##.....##.......",
        "..##.........####...",
        ".#...............##.",
        "####################",
    ];
    for (x, y) in [(0.14, 0.24), (0.47, 0.16), (0.76, 0.30)] {
        art(w * x, h * y, 2.0, &cloud, soft);
    }
    sheet.rect(0.0, ground, w, dot, &Ink::plain(ink, 1.0).sharp());
    let mut chance = Chance::new(5);
    for _ in 0..90 {
        let (x, y) = (
            chance.one() * w,
            ground + dot * (3.0 + (chance.one() * 7.0).floor()),
        );
        sheet.rect(
            (x / dot).floor() * dot,
            y,
            dot * (1.0 + chance.below(4) as f32),
            dot,
            &Ink::plain(ink, 0.7).sharp(),
        );
    }
}

/// A window with a desktop in it, with a window in it
fn all_the_way(sheet: &mut Sheet, ask: &Ask) {
    let (w, h) = sheet.size();
    let [back, gray, title] = [0, 1, 2].map(|i| ask.color(i));
    sheet.clear(back);
    let (mut x, mut y, mut wide, mut high) = (0.0, 0.0, w, h);
    for i in 0..14 {
        let (nw, nh) = (wide * 0.80, high * 0.80);
        x += (wide - nw) * if i % 2 == 0 { 0.62 } else { 0.40 };
        y += (high - nh) * 0.46;
        (wide, high) = (nw, nh);
        let unit = high / 90.0;
        let bar = unit * 6.5;
        sheet.rect(
            x + unit * 2.0,
            y + unit * 2.0,
            wide,
            high,
            &Ink::plain([0.0; 3], 0.25),
        );
        sheet.rect(x, y, wide, high, &Ink::plain([0.05; 3], 1.0));
        sheet.rect(
            x,
            y,
            wide - unit * 0.5,
            high - unit * 0.5,
            &Ink::plain(mix(gray, [1.0; 3], 0.8), 1.0),
        );
        sheet.rect(
            x + unit * 0.5,
            y + unit * 0.5,
            wide - unit,
            high - unit,
            &Ink::plain(gray, 1.0),
        );
        let (ix, iw) = (x + unit * 1.5, wide - unit * 3.0);
        sheet.rect(
            ix,
            y + unit * 1.5,
            iw,
            bar,
            &Ink::linear(
                (ix, 0.0),
                (ix + iw, 0.0),
                &[
                    (0.0, title, 1.0),
                    (1.0, mix(title, hex(0x3a8fd8), 0.7), 1.0),
                ],
            ),
        );
        for k in 0..3 {
            let bx = ix + iw - unit * (6.2 + k as f32 * 6.0);
            sheet.rect(
                bx,
                y + unit * 2.4,
                unit * 5.2,
                unit * 4.7,
                &Ink::plain(mix(gray, [1.0; 3], 0.5), 1.0),
            );
            sheet.rect(
                bx + unit * 0.5,
                y + unit * 2.9,
                unit * 4.7,
                unit * 4.2,
                &Ink::plain(scale(gray, 0.9), 1.0),
            );
        }
        if let Some(path) = text::line(if i == 13 { "turtle" } else { "window" }, Font::Pixel).0 {
            sheet.place(
                &path,
                &Ink::plain([1.0; 3], 1.0),
                put(ix + unit * 2.0, y + unit * 6.4, 0.0, unit * 5.6),
            );
        }
        (x, y) = (ix, y + unit * 1.5 + bar + unit);
        (wide, high) = (iw, high - bar - unit * 4.0);
        let shade = mix(back, [1.0; 3], if i % 2 == 0 { 0.10 } else { 0.0 });
        sheet.rect(x, y, wide, high, &Ink::plain(shade, 1.0));
        // Some icons
        for k in 0..3 {
            let iy = y + unit * (4.0 + 15.0 * k as f32);
            sheet.rect(
                x + unit * 4.0,
                iy,
                unit * 7.0,
                unit * 6.0,
                &Ink::plain([hex(0xf4e27a), hex(0xe8e8e8), hex(0x9fd0f0)][k], 1.0),
            );
            sheet.rect(
                x + unit * 2.5,
                iy + unit * 7.5,
                unit * 10.0,
                unit * 1.2,
                &Ink::plain([1.0; 3], 0.8),
            );
        }
    }
}

fn sleepy_moon(sheet: &mut Sheet, ask: &Ask) {
    let (w, h) = sheet.size();
    let [night, low, light] = [0, 1, 2].map(|i| ask.color(i));
    let (cx, cy, r) = (w * 0.5, h * 0.44, h * 0.21);
    let colors = [night, low, mix(low, hex(0xf0a8b8), 0.55)];
    sheet.shade(|x, y| {
        ramp(&colors, smooth(0.0, 1.15, y / h))
            .map(|c| c + 0.02 * soft(x / h * 3.0, y / h * 3.0, 1))
    });
    stars(sheet, 300, 0.75, 8);
    sheet.glow(cx, cy, r * 3.2, light, 0.35);
    let face = [(0.0, mix(light, [1.0; 3], 0.5), 1.0), (1.0, light, 1.0)];
    sheet.circle(
        cx,
        cy,
        r,
        &Ink::radial((cx - r * 0.3, cy - r * 0.4), r * 1.6, &face),
    );
    for (x, y, size) in [
        (-0.55, -0.45, 0.14),
        (0.52, 0.52, 0.17),
        (0.66, -0.30, 0.09),
        (-0.20, -0.72, 0.08),
    ] {
        sheet.circle(
            cx + x * r,
            cy + y * r,
            size * r,
            &Ink::plain(scale(light, 0.90), 1.0),
        );
    }
    let line = Ink::plain(hex(0x6a4a3a), 0.9);
    for side in [-1.0, 1.0] {
        let eye: Vec<_> = (0..=12)
            .map(|i| {
                let a = PI * i as f32 / 12.0;
                (
                    cx + side * r * 0.36 + a.cos() * r * 0.17,
                    cy + r * 0.02 + a.sin() * r * 0.10,
                )
            })
            .collect();
        if let Some(path) = curve(&eye, false) {
            sheet.stroke(&path, &line, r * 0.035);
        }
        sheet.circle(
            cx + side * r * 0.58,
            cy + r * 0.24,
            r * 0.12,
            &Ink::plain(hex(0xff8f8f), 0.35),
        );
    }
    if let Some(path) = curve(
        &[
            (cx - r * 0.09, cy + r * 0.30),
            (cx, cy + r * 0.35),
            (cx + r * 0.09, cy + r * 0.30),
        ],
        false,
    ) {
        sheet.stroke(&path, &line, r * 0.03);
    }
    // A cap for the night
    let go = |x: f32, y: f32| (cx + x * r, cy + y * r);
    let cap = [
        (-0.86, -0.50),
        (-0.45, -1.16),
        (0.35, -1.50),
        (1.05, -1.18),
        (1.42, -0.52),
        (1.05, -0.74),
        (0.72, -0.72),
        (0.0, -0.86),
    ]
    .map(|(x, y)| go(x, y));
    if let Some(path) = curve(&cap, true) {
        sheet.fill(&path, &Ink::plain(hex(0x7a5cc8), 1.0));
    }
    if let Some(path) = curve(
        &[go(-0.90, -0.44), go(-0.10, -0.84), go(0.78, -0.66)],
        false,
    ) {
        sheet.stroke(&path, &Ink::plain(hex(0xf5f0ff), 1.0), r * 0.17);
    }
    let (x, y) = go(1.44, -0.45);
    sheet.circle(x, y, r * 0.14, &Ink::plain(hex(0xf5f0ff), 1.0));
    for (i, size) in [0.16, 0.24, 0.34].into_iter().enumerate() {
        let t = i as f32;
        if let Some(path) = text::centered("z", Font::Round, r * size * 2.2) {
            sheet.place(
                &path,
                &Ink::plain([1.0; 3], 0.85 - t * 0.15),
                put(
                    cx + r * (1.55 + 0.42 * t),
                    cy - r * (0.85 + 0.42 * t),
                    0.2,
                    1.0,
                ),
            );
        }
    }
    for (x, y, size) in [
        (0.04, 0.96, 0.24),
        (0.34, 1.02, 0.25),
        (0.68, 0.99, 0.26),
        (1.00, 0.95, 0.25),
        (0.50, 0.73, 0.085),
    ] {
        puff(
            sheet,
            w * x,
            h * y,
            h * size,
            mix([1.0; 3], low, 0.18),
            mix(low, hex(0xf0a8b8), 0.4),
            0.96,
        );
    }
}
