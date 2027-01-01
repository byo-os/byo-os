//! Our logo, abstract pictures and landscapes

use std::f32::consts::{PI, TAU};

use super::{Ask, Group, Wall};
use crate::draw::{
    Color, Ink, Sheet, add, below, curve, hex, mix, open, polygon, put, ramp, rounded, scale,
    smooth,
};
use crate::logo;
use crate::noise::{Chance, at, rough, soft};
use crate::text::{self, Font};

const fn wall(
    (id, label): (&'static str, &'static str),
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

pub static LOGOS: &[Wall] = &[
    wall(
        ("logo-stack", tr_later!("Stacked Letters")),
        Group::Logo,
        &["paper"],
        &[0xf4f1ea, 0x1d1d1f],
        &[0x141416, 0xf4f1ea],
        logo_stack,
    ),
    wall(
        ("logo-neon", tr_later!("Neon Sign")),
        Group::Logo,
        &["redwood-classic"],
        &[0x0d0a14, 0x2a1f3a],
        &[],
        logo_neon,
    ),
    wall(
        ("logo-blueprint", tr_later!("Blueprint")),
        Group::Logo,
        &["menlo-classic"],
        &[0x1c4e8f, 0xdcebff],
        &[0x0b2344, 0x9cc4f5],
        logo_blueprint,
    ),
    wall(
        ("logo-echo", tr_later!("Echo")),
        Group::Logo,
        &[],
        &[0xffffff],
        &[0x000000],
        logo_echo,
    ),
    wall(
        ("logo-glass", tr_later!("Glass Letters")),
        Group::Logo,
        &["redmond-glass", "cupertino-pinstripe"],
        &[0xcfe8ff, 0xffd9ec, 0xfff3c9],
        &[0x0a1830, 0x2b1038, 0x3a2608],
        logo_glass,
    ),
    wall(
        ("logo-prompt", tr_later!("Terminal Prompt")),
        Group::Logo,
        &[],
        &[0x0b0f0c, 0x35ff6b],
        &[],
        logo_prompt,
    ),
];

pub static ABSTRACT: &[Wall] = &[
    wall(
        // Translators: The name of an abstract wallpaper
        ("bloom", tr_later!("Bloom")),
        Group::Abstract,
        &["redmond-glass"],
        &[0xdcebfb, 0x1f6fe5, 0x7cc5ff, 0x0a3fb0],
        &[0x050b1c, 0x0f4bd0, 0x58b0ff, 0x061a5c],
        bloom,
    ),
    wall(
        ("bloom-rose", tr_later!("Bloom, Rose")),
        Group::Abstract,
        &[],
        &[0xfbe6ea, 0xe5396f, 0xffb08a, 0x8f1457],
        &[0x17060f, 0xc42a60, 0xff9a70, 0x4a0a34],
        bloom,
    ),
    wall(
        // Translators: A wallpaper with long, smooth waves like those of the sea
        ("swell", tr_later!("Swell")),
        Group::Abstract,
        &[],
        &[0xffe3b8, 0xff9a5a, 0xf2556b, 0xb32f86, 0x5b2a9b, 0x23217a],
        &[0x2a1b4d, 0x45226b, 0x5c2377, 0x3a1b6b, 0x1a1750, 0x0a0c2c],
        swell,
    ),
    wall(
        ("swell-sea", tr_later!("Swell, Sea")),
        Group::Abstract,
        &["cupertino-pinstripe"],
        &[0xe9f8f4, 0xa5e3df, 0x54bfd0, 0x258bbd, 0x17589a, 0x10306b],
        &[0x12343b, 0x10505a, 0x0c4562, 0x0a3157, 0x071f43, 0x04102a],
        swell,
    ),
    wall(
        ("satin", tr_later!("Satin")),
        Group::Abstract,
        &[],
        &[0xe8ddff, 0x8a63e8, 0xff8fc4],
        &[0x120a2c, 0x5a35c0, 0xd04a94],
        satin,
    ),
    wall(
        ("satin-graphite", tr_later!("Satin, Graphite")),
        Group::Abstract,
        &["redwood-classic"],
        &[0xdadde2, 0x8d939e, 0xffffff],
        &[0x0b0c0e, 0x2d3138, 0x6a717d],
        satin,
    ),
    wall(
        ("mesh", tr_later!("Soft Colors")),
        Group::Abstract,
        &["paper"],
        &[0xfff4e0, 0xffb8c9, 0xb9a8ff, 0x9fe6e0, 0xffe08a],
        &[0x10131f, 0x5b2250, 0x2f2a78, 0x0f5560, 0x54401a],
        mesh,
    ),
    wall(
        ("facets", tr_later!("Facets")),
        Group::Abstract,
        &[],
        &[0xf7d9c4, 0xe98f7b, 0xa05a8a, 0x3e4a89],
        &[0x392a55, 0x25305f, 0x16213f, 0x0a0f20],
        facets,
    ),
    wall(
        ("facets-ice", tr_later!("Facets, Ice")),
        Group::Abstract,
        &["redmond-glass"],
        &[0xf4fbff, 0xbfe3f2, 0x7db7d8, 0x3f7fae],
        &[0x214a66, 0x15344c, 0x0c2032, 0x060f1a],
        facets,
    ),
    wall(
        ("contours", tr_later!("Contour Lines")),
        Group::Abstract,
        &["paper"],
        &[0xf3efe4, 0xe4dcc6, 0x7a6f55],
        &[0x12201c, 0x1a2e28, 0x6fa88f],
        contours,
    ),
    wall(
        ("marbled", tr_later!("Marbled Ink")),
        Group::Abstract,
        &["workstation-classic", "mountain-view-studio"],
        &[0xf4ecdd, 0x27406b, 0xc2573f, 0xe0b45a, 0xf4ecdd],
        &[0x11131c, 0x2b4a80, 0x8a3b2f, 0x9a7a3c, 0x11131c],
        marbled,
    ),
    wall(
        ("halftone", tr_later!("Halftone")),
        Group::Abstract,
        &[],
        &[0xffe14d, 0xf23d5e],
        &[0x1b1034, 0xe0357c],
        halftone,
    ),
    wall(
        ("paper-shapes", tr_later!("Cut Paper")),
        Group::Abstract,
        &["paper"],
        &[0xe9ddff, 0xd0bcff, 0xb69df8, 0x9a82db, 0xffd8e4, 0x6750a4],
        &[0x1d1b20, 0x36343b, 0x4a4458, 0x4f378b, 0x633b48, 0x7f67be],
        paper_shapes,
    ),
    wall(
        ("paper-shapes-sage", tr_later!("Cut Paper, Sage")),
        Group::Abstract,
        &["paper"],
        &[0xdfeed8, 0xbfdcb6, 0x9cc592, 0x7bab71, 0xf6e3b4, 0x3f6837],
        &[0x161d14, 0x2a3527, 0x36482f, 0x2c5022, 0x4f4520, 0x5f8a55],
        paper_shapes,
    ),
    wall(
        ("aqua", tr_later!("Aqua")),
        Group::Abstract,
        &["cupertino-pinstripe"],
        &[0x2e63b8, 0x6fa6e6, 0xcfe4fb],
        &[0x0a1e4a, 0x1f4c9c, 0x6d9fe2],
        aqua,
    ),
    wall(
        ("aqua-graphite", tr_later!("Aqua, Graphite")),
        Group::Abstract,
        &["cupertino-pinstripe"],
        &[0x6f7985, 0xa7b0bb, 0xe4e8ec],
        &[0x23272d, 0x4a515b, 0x8b95a1],
        aqua,
    ),
    wall(
        ("glow", tr_later!("Afterglow")),
        Group::Abstract,
        &["redmond-glass"],
        &[0x0b4f86, 0x2fb7c9, 0xb9f26b, 0xffffff],
        &[0x03162e, 0x0b5a78, 0x4f9a3a, 0xd8ffe8],
        glow,
    ),
    wall(
        // Translators: A wallpaper that looks like glazed ceramics
        ("glaze", tr_later!("Glazed")),
        Group::Abstract,
        &["ceramic"],
        &[0x4f79b7, 0x7fa4d6, 0xdfeaf7],
        &[0x1a2c48, 0x2f4c78, 0x8fb0dd],
        glaze,
    ),
    wall(
        ("orbits", tr_later!("Orbits")),
        Group::Abstract,
        &["mountain-view-studio"],
        &[0xf2f0eb, 0x24304f, 0xe2563b, 0x3b8ea5, 0xe9b44c],
        &[0x0e1220, 0xc9d3ee, 0xe2563b, 0x3b8ea5, 0xe9b44c],
        orbits,
    ),
];

pub static SCENES: &[Wall] = &[
    wall(
        ("meadow", tr_later!("Green Hill")),
        Group::Scene,
        &["redmond-blue"],
        &[0x2f6fd0, 0xbfe0fb, 0x8fc13e, 0x3f7d1e],
        &[0x060d26, 0x24386b, 0x1f4a2c, 0x0a1f16],
        meadow,
    ),
    wall(
        ("clouds", tr_later!("Clouds")),
        Group::Scene,
        &["redmond-classic"],
        &[0x3d7cc9, 0xa9cdf0, 0xffffff],
        &[0x080f22, 0x1d2f55, 0x5f7199],
        clouds,
    ),
    wall(
        ("spheres", tr_later!("Mirror Spheres")),
        Group::Scene,
        &["redwood-classic", "mountain-view-studio"],
        &[0x5f8fd0, 0xe7eefb, 0xe8e2d6, 0x8a2f2b],
        &[0x05070d, 0x28304a, 0x5d6478, 0x1a1c24],
        spheres,
    ),
    wall(
        ("ridges", tr_later!("Misty Ridges")),
        Group::Scene,
        &["ceramic"],
        &[0xffe9cf, 0xf7b58c, 0xb5728a, 0x51406f, 0x1f1d3d],
        &[0x1b2644, 0x243459, 0x1a2747, 0x101a33, 0x060b1a],
        ridges,
    ),
    wall(
        ("dunes", tr_later!("Dunes")),
        Group::Scene,
        &["cupertino-pinstripe"],
        &[0x9cc4e4, 0xf9dfc0, 0xe8a561, 0x8a4a2b],
        &[0x0c1230, 0x3a3468, 0x4b4a86, 0x12122e],
        dunes,
    ),
    wall(
        ("northern-lights", tr_later!("Northern Lights")),
        Group::Scene,
        &["redmond-glass"],
        &[0x050a1c, 0x37f2a0, 0x6a5cff],
        &[],
        northern_lights,
    ),
    wall(
        ("planet", tr_later!("Ringed Planet")),
        Group::Scene,
        &["redwood-classic", "menlo-classic"],
        &[0x0a0a18, 0xe2b981, 0x8d5a4a],
        &[],
        planet,
    ),
];

// -- The logo --------------------------------------------------------------------

/// Draws the letters with their middle at a place, and what each is filled with.
fn letters(sheet: &mut Sheet, x: f32, y: f32, size: f32, inks: [&Ink; 3]) {
    let to = tiny_skia::Transform::from_row(
        size,
        0.0,
        0.0,
        size,
        x - logo::WIDTH * size / 2.0,
        y - size / 2.0,
    );
    for (letter, ink) in logo::letters().iter().zip(inks) {
        if let Some(path) = letter.clone().transform(to) {
            sheet.fill(&path, ink);
        }
    }
}

fn logo_stack(sheet: &mut Sheet, ask: &Ask) {
    let (w, h) = sheet.size();
    sheet.clear(ask.color(0));
    let size = (h * 0.30).min(w * 0.24);
    // Each letter is a row that goes on and on.
    let rows = (h / size * 1.1).ceil() as i32;
    let all = logo::letters();
    for row in 0..rows {
        let y = (row as f32 + 0.5) * size / 1.1 - size * 0.1 - size * 0.42;
        let shift = at(row, 0, 3) * size * 2.5;
        let mut x = -shift;
        let mut i = row as usize;
        while x < w {
            let letter = &all[i % 3];
            let bounds = letter.bounds();
            let (left, width) = (bounds.left(), bounds.width());
            let is_bright = at(i as i32, row, 5) < 0.28;
            let (color, alpha) = match is_bright {
                true => (logo::COLORS[i % 3], 1.0),
                false => (ask.color(1), 0.07),
            };
            let letter_size = size * 0.84;
            let to = put(x - left * letter_size, y, 0.0, letter_size);
            sheet.place(letter, &Ink::plain(color, alpha), to);
            x += (width + 0.09) * letter_size;
            i += 1;
        }
    }
}

fn logo_neon(sheet: &mut Sheet, ask: &Ask) {
    let (w, h) = sheet.size();
    let (dark, wall) = (ask.color(0), ask.color(1));
    // A wall of bricks that the letters shine on
    let size = (h * 0.30).min(w * 0.26);
    let (bw, bh) = (h * 0.11, h * 0.042);
    sheet.shade(|x, y| {
        let row = (y / bh).floor();
        let x = x + if row as i32 % 2 == 0 { 0.0 } else { bw / 2.0 };
        let (fx, fy) = ((x / bw).fract() * bw, (y / bh).fract() * bh);
        let edge = fx.min(bw - fx).min(fy).min(bh - fy) / h;
        let tone = 0.7 + 0.5 * at((x / bw) as i32, row as i32, 9);
        let grain = rough(x / h * 60.0, y / h * 60.0, 3, 4) * 0.5 + 0.6;
        mix(
            dark,
            scale(wall, tone * grain),
            smooth(0.0008, 0.0035, edge),
        )
    });
    let (cx, cy) = (w / 2.0, h * 0.47);
    let places = [-0.96, 0.04, 0.92];
    for (place, color) in places.iter().zip(logo::COLORS) {
        sheet.glow(cx + place * size, cy, size * 2.1, color, 0.34);
    }
    let to = put(cx - logo::WIDTH * size / 2.0, cy - size / 2.0, 0.0, size);
    for (letter, color) in logo::letters().into_iter().zip(logo::COLORS) {
        let Some(path) = letter.transform(to) else {
            continue;
        };
        for (width, alpha) in [(0.15, 0.06), (0.10, 0.10), (0.06, 0.22), (0.032, 1.0)] {
            sheet.stroke(&path, &Ink::plain(color, alpha).lit(), size * width);
        }
        sheet.stroke(
            &path,
            &Ink::plain(mix(color, [1.0; 3], 0.82), 1.0),
            size * 0.014,
        );
    }
}

fn logo_blueprint(sheet: &mut Sheet, ask: &Ask) {
    let (w, h) = sheet.size();
    let (paper, line) = (ask.color(0), ask.color(1));
    sheet.shade(|x, y| {
        let wear = rough(x / h * 3.0, y / h * 3.0, 5, 2) - 0.5;
        scale(paper, 1.0 + wear * 0.18)
    });
    let step = h / 36.0;
    let thin = (h / 1400.0).max(0.6);
    for i in 0..(w / step) as i32 + 1 {
        let much = if i % 4 == 0 { 0.22 } else { 0.09 };
        sheet.rect(i as f32 * step, 0.0, thin, h, &Ink::plain(line, much));
    }
    for i in 0..37 {
        let much = if i % 4 == 0 { 0.22 } else { 0.09 };
        sheet.rect(0.0, i as f32 * step, w, thin, &Ink::plain(line, much));
    }
    let size = ((h * 0.36).min(w * 0.28) / step / 4.0).round().max(1.0) * step * 4.0;
    let (left, top) = (w / 2.0 - logo::WIDTH * size / 2.0, h / 2.0 - size / 2.0);
    let (right, bottom) = (left + logo::WIDTH * size, top + size);
    let strong = thin * 2.4;
    for letter in logo::letters() {
        if let Some(path) = letter.transform(put(left, top, 0.0, size)) {
            sheet.fill(&path, &Ink::plain(line, 0.10));
            sheet.stroke(&path, &Ink::plain(line, 0.95), strong);
        }
    }
    // What it was constructed with
    let ink = Ink::plain(line, 0.45);
    let (ox, oy) = (left + 2.0345 * size, top + size / 2.0);
    for r in [0.255, 0.501, 0.62] {
        if let Some(path) = tiny_skia::PathBuilder::from_circle(ox, oy, r * size) {
            sheet.stroke(&path, &ink, thin);
        }
    }
    let far = size * 0.35;
    for y in [top, oy, bottom] {
        sheet.line((left - far, y), (right + far, y), thin, &ink);
    }
    for x in [left, left + 0.765 * size, left + 1.605 * size, ox, right] {
        sheet.line((x, top - far), (x, bottom + far), thin, &ink);
    }
    for (a, b) in [(0.71, 1.17), (1.605, 1.07), (0.71, 0.80), (1.605, 0.80)] {
        let (x, slope) = (left + a * size, (b - 1.0) * size);
        sheet.line(
            (x - slope, top - far),
            (x + slope, bottom + far),
            thin,
            &ink,
        );
    }
    let note = |sheet: &mut Sheet, text: &str, x: f32, y: f32| {
        if let Some(path) = text::line(text, Font::Mono).0 {
            let path = path.transform(put(x, y, 0.0, step * 0.62));
            path.iter()
                .for_each(|p| sheet.fill(p, &Ink::plain(line, 0.8)));
        }
    };
    note(sheet, "FIG. 1", left - far, top - far - step * 0.4);
    note(
        sheet,
        "BRING YOUR OWN",
        right - size * 0.62,
        bottom + far + step * 0.9,
    );
}

fn logo_echo(sheet: &mut Sheet, ask: &Ask) {
    let (w, h) = sheet.size();
    sheet.clear(ask.color(0));
    let size = (h * 0.17).min(w * 0.15);
    let all = logo::letters();
    let steps = 34;
    // From the outside in, each in another color, as on covers of records
    for i in (0..steps).rev() {
        let wide = (i as f32 / steps as f32).powf(1.5) * size * 9.0;
        for (letter, color) in all.iter().zip(logo::COLORS) {
            let bounds = letter.bounds();
            let (cx, cy) = (w / 2.0 - logo::WIDTH * size / 2.0, h / 2.0 - size / 2.0);
            let Some(path) = letter.clone().transform(put(cx, cy, 0.0, size)) else {
                continue;
            };
            let _ = bounds;
            let color = match i % 2 {
                0 => mix(color, ask.color(0), i as f32 / steps as f32 * 0.85),
                _ => ask.color(0),
            };
            let ink = Ink::plain(color, 1.0);
            if i > 0 {
                sheet.stroke(&path, &ink, wide);
            }
            if i < 2 {
                sheet.fill(
                    &path,
                    &Ink::plain(if i == 0 { color } else { ask.color(0) }, 1.0),
                );
            }
        }
    }
}

fn logo_glass(sheet: &mut Sheet, ask: &Ask) {
    let (w, h) = sheet.size();
    let colors = ask.ramp();
    sheet.shade(|x, y| {
        let warp = soft(x / h * 1.3, y / h * 1.3, 8) - 0.5;
        ramp(&colors, (x / w * 0.7 + y / h * 0.3) + warp * 0.35)
    });
    let size = (h * 0.46).min(w * 0.33);
    let (x, y) = (w / 2.0, h / 2.0);
    for i in (1..14).rev() {
        let (dy, soft) = (
            size * 0.012 * i as f32,
            Ink::plain([0.0, 0.03, 0.12], 0.014),
        );
        letters(
            sheet,
            x,
            y + dy,
            size * (1.0 + 0.0015 * i as f32),
            [&soft, &soft, &soft],
        );
    }
    let (top, bottom) = (y - size / 2.0, y + size / 2.0);
    let glass = logo::COLORS.map(|c| {
        let bright = mix(c, [1.0; 3], 0.35);
        let all = [
            (0.0, bright, 0.80),
            (0.5, c, 0.55),
            (1.0, mix(c, [1.0; 3], 0.15), 0.85),
        ];
        Ink::linear((0.0, top), (0.0, bottom), &all)
    });
    letters(sheet, x, y, size, [&glass[0], &glass[1], &glass[2]]);
    let to = put(x - logo::WIDTH * size / 2.0, top, 0.0, size);
    for letter in logo::letters() {
        let Some(path) = letter.transform(to) else {
            continue;
        };
        let rim = [
            (0.0, [1.0; 3], 0.95),
            (0.4, [1.0; 3], 0.15),
            (1.0, [1.0; 3], 0.55),
        ];
        sheet.stroke(
            &path,
            &Ink::linear((0.0, top), (0.0, bottom), &rim),
            size * 0.010,
        );
    }
}

fn logo_prompt(sheet: &mut Sheet, ask: &Ask) {
    let (w, h) = sheet.size();
    let (back, ink) = (ask.color(0), ask.color(1));
    sheet.clear(back);
    let size = (h * 0.13).min(w * 0.085);
    let (path, width) = text::line("~ % byo", Font::Mono);
    let left = (w - (width + 0.65) * size) / 2.0;
    if let Some(path) = path.and_then(|p| p.transform(put(left, h * 0.53, 0.0, size))) {
        sheet.fill(&path, &Ink::plain(ink, 1.0));
    }
    let at = left + (width + 0.08) * size;
    sheet.rect(
        at,
        h * 0.53 - size * 0.74,
        size * 0.52,
        size * 0.92,
        &Ink::plain(ink, 1.0),
    );
    sheet.glow(w / 2.0, h * 0.49, h * 0.9, ink, 0.07);
    // The lines and the round glass of an old screen
    let line = (h / 270.0).max(2.0);
    sheet.change(|x, y, c| {
        let (u, v) = (x / w * 2.0 - 1.0, y / h * 2.0 - 1.0);
        let dark = 1.0 - 0.45 * (u * u * 0.5 + v * v * 0.5).powf(1.4);
        let row = 0.84 + 0.16 * (y / line * TAU).sin();
        scale(c, dark * row)
    });
}

// -- Abstract --------------------------------------------------------------------

/// Sheets that are folded like petals, with light on their edges
fn bloom(sheet: &mut Sheet, ask: &Ask) {
    let (w, h) = sheet.size();
    let (back, main, edge, deep) = (ask.color(0), ask.color(1), ask.color(2), ask.color(3));
    let (cx, cy) = (w * 0.5, h * 0.70);
    sheet.shade(|x, y| {
        let far = ((x - cx).powi(2) + (y - cy).powi(2)).sqrt() / h;
        mix(mix(back, main, 0.28), back, far * 1.1)
    });
    let count = 15;
    for layer in 0..3 {
        let size = h * [0.80, 0.63, 0.44][layer];
        for i in 0..count {
            // From the outside to the middle, so that those in the middle are in front
            let i = if i % 2 == 0 { i / 2 } else { count - 1 - i / 2 };
            let t = i as f32 / (count - 1) as f32 * 2.0 - 1.0;
            let wobble = at(i, layer as i32, 6) - 0.5;
            let turn = t * 1.75 + wobble * 0.16 + layer as f32 * 0.05;
            let long = size * (1.0 - 0.22 * t * t + wobble * 0.2);
            let wide = long * 0.30;
            let bend = (t * 0.5 + wobble * 0.4) * long * 0.35;
            let (sin, cos) = turn.sin_cos();
            let go = |x: f32, y: f32| (cx + x * cos + y * sin, cy + x * sin - y * cos);
            let shape = [
                (0.0, -long * 0.02),
                (-wide * 0.75, long * 0.38),
                (-wide * 0.55 + bend * 0.5, long * 0.80),
                (bend, long),
                (wide * 0.60 + bend * 0.5, long * 0.84),
                (wide * 0.85, long * 0.42),
            ]
            .map(|(x, y)| go(x, y));
            let Some(path) = curve(&shape, true) else {
                continue;
            };
            for s in 1..5 {
                let all = put(0.0, h * 0.005 * s as f32, 0.0, 1.0);
                sheet.place(&path, &Ink::plain(scale(deep, 0.5), 0.05), all);
            }
            let (a, b) = (go(-wide, long * 0.5), go(wide, long * 0.6));
            let tone = 0.15 + 0.5 * at(i, layer as i32, 12);
            let all = [
                (0.0, mix(main, edge, 0.9), 1.0),
                (0.10, mix(main, edge, 0.35), 1.0),
                (0.55, mix(main, deep, tone), 1.0),
                (0.92, mix(deep, main, 0.45), 1.0),
                (1.0, edge, 1.0),
            ];
            sheet.fill(&path, &Ink::linear(a, b, &all));
            // It gets darker where they all come from.
            let shade = [(0.0, deep, 0.75), (0.45, deep, 0.15), (1.0, deep, 0.0)];
            sheet.fill(&path, &Ink::radial((cx, cy), long * 0.9, &shade));
            let light = [
                (0.0, [1.0; 3], 0.0),
                (0.7, mix(edge, [1.0; 3], 0.4), 0.35),
                (1.0, [1.0; 3], 0.75),
            ];
            let (a, b) = (go(0.0, 0.0), go(bend, long));
            sheet.stroke(&path, &Ink::linear(a, b, &light), h * 0.0016);
        }
    }
}

/// Soft waves, one in front of the other
fn swell(sheet: &mut Sheet, ask: &Ask) {
    let (w, h) = sheet.size();
    let colors = ask.ramp();
    sheet.shade(|x, y| {
        mix(
            colors[0],
            colors[1],
            smooth(0.0, 0.75, y / h + 0.15 * (x / w - 0.5)),
        )
    });
    let last = 7;
    for i in 0..last {
        let t = i as f32 / (last - 1) as f32;
        let top = h * (0.26 + t * 0.56);
        let high = h * (0.16 - 0.055 * t);
        let phase = i as f32 * 2.3;
        let points: Vec<_> = (-1..=14)
            .map(|k| {
                let u = k as f32 / 13.0;
                let wave = (u * TAU * 0.8 + phase).sin() * 0.65
                    + (u * TAU * 1.7 + phase * 1.7).sin() * 0.28;
                (u * w, top + wave * high)
            })
            .collect();
        let Some(all) = below(&points, h * 1.1) else {
            continue;
        };
        for s in (1..9).rev() {
            let ink = Ink::plain(scale(colors[colors.len() - 1], 0.6), 0.028);
            sheet.place(&all, &ink, put(0.0, -h * 0.0042 * s as f32, 0.0, 1.0));
        }
        let own = 0.15 + t * 0.85;
        let (bright, deep) = (ramp(&colors[1..], own - 0.18), ramp(&colors[1..], own));
        let side = if i % 2 == 0 { (0.0, w) } else { (w, 0.0) };
        let light = [(0.0, mix(bright, [1.0; 3], 0.16), 1.0), (1.0, deep, 1.0)];
        sheet.fill(
            &all,
            &Ink::linear((side.0, top - high), (side.1, top + h * 0.35), &light),
        );
    }
}

/// Cloth with light on its folds
fn satin(sheet: &mut Sheet, ask: &Ask) {
    let h = sheet.height();
    let (deep, main, shine) = match ask.is_light {
        true => (ask.color(1), ask.color(0), ask.color(2)),
        false => (ask.color(0), ask.color(1), ask.color(2)),
    };
    let fold = |x: f32, y: f32| {
        let u = x * 0.8 + y * 0.45;
        let warp = soft(x * 1.1, y * 1.1, 3) * 2.4 + soft(x * 2.3 + 7.0, y * 1.7, 5) * 0.8;
        (u * 5.2 + warp * 2.9).sin() * 0.5 + (u * 2.6 - warp * 2.4).cos() * 0.5
    };
    sheet.shade(|x, y| {
        let (x, y) = (x / h, y / h);
        let e = 0.002;
        let here = fold(x, y);
        let (dx, dy) = ((fold(x + e, y) - here) / e, (fold(x, y + e) - here) / e);
        let long = (dx * dx * 0.05 + dy * dy * 0.05 + 1.0).sqrt();
        let light = (-dx * 0.17 - dy * 0.14 + 0.35) / long;
        let base = mix(deep, main, smooth(-0.35, 0.85, light));
        let color = mix(base, shine, smooth(-0.3, 1.0, here) * 0.22);
        add(
            color,
            mix(shine, [1.0; 3], 0.6),
            smooth(0.62, 0.95, light).powi(2) * 0.16,
        )
    });
}

fn mesh(sheet: &mut Sheet, ask: &Ask) {
    let (w, h) = sheet.size();
    let colors = ask.ramp();
    let places = [(0.15, 0.2), (0.8, 0.12), (0.9, 0.85), (0.25, 0.95)];
    sheet.shade(|x, y| {
        let (u, v) = (x / w, y / h);
        let (u, v) = (
            u + (soft(u * 2.2, v * 2.2, 1) - 0.5) * 0.5,
            v + (soft(u * 2.2 + 9.0, v * 2.2, 2) - 0.5) * 0.5,
        );
        let mut color = colors[0];
        for ((cx, cy), own) in places.iter().zip(&colors[1..]) {
            let far = (u - cx).powi(2) + (v - cy).powi(2);
            color = mix(color, *own, (-far * 4.5).exp());
        }
        color
    });
}

/// Triangles in the light
fn facets(sheet: &mut Sheet, ask: &Ask) {
    let (w, h) = sheet.size();
    let colors = ask.ramp();
    sheet.clear(colors[0]);
    let size = h / 7.5;
    let place = |i: i32, k: i32| {
        let shift = if k % 2 == 0 { 0.0 } else { 0.5 };
        let (dx, dy) = (at(i, k, 1) - 0.5, at(i, k, 2) - 0.5);
        (
            (i as f32 + shift + dx * 0.62) * size,
            (k as f32 + dy * 0.62) * size * 0.9,
        )
    };
    let high = |i: i32, k: i32| at(i, k, 3);
    for k in -1..(h / size / 0.9) as i32 + 2 {
        for i in -2..(w / size) as i32 + 2 {
            let o = if k.rem_euclid(2) == 0 { 0 } else { 1 };
            let all = [
                [(i, k), (i + 1, k), (i + o, k + 1)],
                [(i + 1, k), (i + o, k + 1), (i + 1 + o, k + 1)],
            ];
            for corners in all {
                let p = corners.map(|(a, b)| place(a, b));
                let z = corners.map(|(a, b)| high(a, b));
                let mid = (p[0].1 + p[1].1 + p[2].1) / 3.0 / h;
                let side = (p[0].0 + p[1].0 + p[2].0) / 3.0 / w;
                let lean = (z[1] - z[0]) * 0.6 + (z[2] - z[0]) * 0.5;
                let base = ramp(&colors, mid * 0.75 + side * 0.25);
                let color = add(base, [1.0; 3], lean * 0.16);
                if let Some(path) = polygon(&p) {
                    sheet.fill(&path, &Ink::plain(color, 1.0));
                    // Otherwise, one sees the edges of each.
                    sheet.stroke(&path, &Ink::plain(color, 1.0), 0.8);
                }
            }
        }
    }
}

fn contours(sheet: &mut Sheet, ask: &Ask) {
    let h = sheet.height();
    let (low, high, line) = (ask.color(0), ask.color(1), ask.color(2));
    let land = |x: f32, y: f32| rough(x / h * 1.9 + 3.0, y / h * 1.9, 4, 21) * 22.0;
    let wide = (h / 1100.0).max(0.7);
    sheet.shade(|x, y| {
        let here = land(x, y);
        let steep = (land(x + 1.0, y) - here).hypot(land(x, y + 1.0) - here);
        let off = (here - here.round()).abs() / steep.max(1e-5);
        let is_main = here.round() as i32 % 5 == 0;
        let (wide, much) = if is_main {
            (wide * 1.5, 0.75)
        } else {
            (wide, 0.38)
        };
        let back = mix(low, high, smooth(6.0, 15.0, here));
        mix(
            back,
            line,
            (1.0 - smooth(wide * 0.5, wide * 0.5 + 1.0, off)) * much,
        )
    });
}

/// Colors on water, as in old books
fn marbled(sheet: &mut Sheet, ask: &Ask) {
    let h = sheet.height();
    let colors = ask.ramp();
    sheet.shade(|x, y| {
        let (x, y) = (x / h * 0.9, y / h * 0.9);
        let a = (rough(x, y, 2, 31), rough(x + 5.2, y + 1.3, 2, 32));
        let b = (
            rough(x + 3.0 * a.0, y + 3.0 * a.1, 2, 33),
            rough(x + 3.0 * a.0 + 1.7, y + 3.0 * a.1 + 9.2, 2, 34),
        );
        let f = rough(x + 2.4 * b.0, y + 2.4 * b.1, 2, 35);
        let bands = (f * 7.0 + b.0 * 2.0).rem_euclid(1.0);
        let color = ramp(&colors, bands);
        mix(
            color,
            colors[1],
            smooth(0.47, 0.5, bands) * (1.0 - smooth(0.5, 0.53, bands)) * 0.7,
        )
    });
}

fn halftone(sheet: &mut Sheet, ask: &Ask) {
    let (w, h) = sheet.size();
    let (back, ink) = (ask.color(0), ask.color(1));
    let other = mix(back, [1.0; 3], if ask.is_light { 0.45 } else { 0.06 });
    sheet.shade(|x, y| {
        mix(
            back,
            other,
            smooth(0.9, 0.0, ((x - w * 0.3) / h).hypot(y / h - 0.4)),
        )
    });
    let step = h / 34.0;
    let ink = Ink::plain(ink, 1.0);
    let turn = 0.35f32;
    let (sin, cos) = turn.sin_cos();
    let far = (w.hypot(h) / step) as i32;
    for k in -far..far {
        for i in -far..far {
            let (a, b) = (i as f32 * step, k as f32 * step);
            let (x, y) = (w / 2.0 + a * cos - b * sin, h / 2.0 + a * sin + b * cos);
            if x < -step || y < -step || x > w + step || y > h + step {
                continue;
            }
            let wave = 0.5 + 0.5 * (x / h * 2.6 + (y / h * 3.1).sin() * 1.1).sin();
            let much = smooth(0.15, 1.15, y / h * 0.95 + wave * 0.42 - 0.12);
            if much > 0.03 {
                sheet.circle(x, y, step * 0.72 * much, &ink);
            }
        }
    }
}

/// Large simple shapes, each on top of the other with a bit of a shadow
fn paper_shapes(sheet: &mut Sheet, ask: &Ask) {
    let (w, h) = sheet.size();
    sheet.clear(ask.color(0));
    let mut layer = |path: Option<tiny_skia::Path>, color: Color| {
        let Some(path) = path else { return };
        for s in (1..10).rev() {
            let all = put(0.0, h * 0.0016 * s as f32, 0.0, 1.0);
            sheet.place(&path, &Ink::plain([0.0; 3], 0.016), all);
        }
        sheet.fill(&path, &Ink::plain(color, 1.0));
    };
    // A flower or a cookie, depending on how deep the bites are
    let wavy = |x: f32, y: f32, r: f32, count: i32, deep: f32, turn: f32| {
        let all: Vec<_> = (0..count * 8)
            .map(|i| {
                let a = i as f32 / (count * 8) as f32 * TAU;
                let r = r * (1.0 + deep * (a * count as f32).cos());
                (x + r * (a + turn).cos(), y + r * (a + turn).sin())
            })
            .collect();
        curve(&all, true)
    };
    layer(
        wavy(w * 0.16, h * 0.22, h * 0.52, 12, 0.045, 0.2),
        ask.color(1),
    );
    layer(
        rounded(w * 0.56, -h * 0.25, h * 0.95, h * 0.80, h * 0.26),
        ask.color(2),
    );
    layer(
        wavy(w * 0.90, h * 0.92, h * 0.50, 4, 0.16, PI / 4.0),
        ask.color(3),
    );
    layer(
        wavy(w * 0.36, h * 1.02, h * 0.36, 8, 0.085, 0.1),
        ask.color(4),
    );
    layer(
        rounded(w * 0.60, h * 0.40, h * 0.58, h * 0.22, h * 0.11),
        ask.color(5),
    );
}

/// Blue arcs with pinstripes, as behind windows with buttons like drops
fn aqua(sheet: &mut Sheet, ask: &Ask) {
    let (w, h) = sheet.size();
    let (deep, main, light) = (ask.color(0), ask.color(1), ask.color(2));
    let line = (h / 220.0).max(2.0).round();
    sheet.shade(|x, y| {
        let (u, v) = (x / w, y / h);
        let mut color = mix(
            main,
            deep,
            smooth(0.0, 1.0, v * 0.8 + (u - 0.5).abs() * 0.5),
        );
        for i in 0..6 {
            let t = i as f32;
            // Large circles whose rims are the arcs
            let (cx, cy) = (0.18 + t * 0.22, 1.55 + t * 0.16);
            let r = 1.05 + t * 0.17;
            let far = ((u - cx) * 1.25).hypot(v - cy) - r;
            let inside = smooth(0.0022, -0.0022, far);
            let soft = (far / 0.34).clamp(-1.0, 0.0).abs();
            color = mix(
                color,
                mix(light, deep, soft.powf(0.45)),
                inside * 0.34 * (1.0 - soft),
            );
            color = add(color, light, (-(far * 90.0).powi(2)).exp() * 0.10);
        }
        let stripe = if (y / line) as i32 % 2 == 0 {
            0.012
        } else {
            -0.012
        };
        add(color, [1.0; 3], stripe)
    });
}

/// Light from below, and soft leaves of it
fn glow(sheet: &mut Sheet, ask: &Ask) {
    let (w, h) = sheet.size();
    let (deep, main, fresh, white) = (ask.color(0), ask.color(1), ask.color(2), ask.color(3));
    let ratio = w / h;
    sheet.shade(|x, y| {
        let (u, v) = (x / h - ratio * 0.5, y / h);
        let far = (u * 0.62).hypot(v - 1.02);
        let mut color = mix(main, deep, smooth(0.05, 1.05, far));
        color = mix(
            color,
            fresh,
            (-((u + 0.35) * 2.0).powi(2) - ((v - 1.0) * 2.6).powi(2)).exp() * 0.8,
        );
        // Rays that turn around the light
        let a = u.atan2(1.15 - v);
        let rays = soft(a * 7.0, 0.5, 4) * 0.6 + soft(a * 17.0, 3.5, 6) * 0.4;
        color = add(
            color,
            white,
            smooth(0.45, 0.95, rays) * smooth(1.25, 0.1, far) * 0.20,
        );
        for i in 0..4 {
            let t = i as f32;
            let line = 0.30 + 0.13 * t + (u * (1.5 + 0.35 * t) + t * 1.4).sin() * (0.16 - 0.02 * t);
            let d = v - line;
            let sheen = if d > 0.0 {
                (-d * (7.0 + t * 2.0)).exp() * 0.17
            } else {
                (d * 260.0).exp() * 0.17
            };
            color = add(color, mix(main, white, 0.55), sheen);
        }
        color
    });
    let mut chance = Chance::new(12);
    for _ in 0..26 {
        let (x, y) = (chance.one() * w, h * (0.35 + 0.65 * chance.one()));
        let r = h * chance.range(0.004, 0.035);
        sheet.circle(x, y, r, &Ink::plain(white, chance.range(0.03, 0.10)));
    }
}

/// Drops of enamel on a plate
fn glaze(sheet: &mut Sheet, ask: &Ask) {
    let (w, h) = sheet.size();
    let (deep, main, light) = (ask.color(0), ask.color(1), ask.color(2));
    sheet.shade(|x, y| {
        let bend = (x / h * 2.0 + (y / h * 2.4).sin()).sin();
        mix(main, deep, smooth(-0.2, 1.3, y / h + bend * 0.18))
    });
    let mut chance = Chance::new(41);
    let mut drops: Vec<(f32, f32, f32)> = Vec::new();
    for _ in 0..1600 {
        let r = h * (0.014 + 0.10 * chance.one().powi(4));
        let (x, y) = (chance.one() * w, chance.one() * h);
        if drops
            .iter()
            .all(|d| (d.0 - x).hypot(d.1 - y) > (d.2 + r) * 1.08)
        {
            drops.push((x, y, r));
        }
    }
    for (x, y, r) in drops {
        let shadow = [
            (0.0, [0.0, 0.02, 0.08], 0.42),
            (0.7, [0.0, 0.02, 0.08], 0.30),
            (1.0, [0.0; 3], 0.0),
        ];
        sheet.circle(
            x + r * 0.16,
            y + r * 0.24,
            r * 1.22,
            &Ink::radial((x + r * 0.16, y + r * 0.24), r * 1.22, &shadow),
        );
        let body = [
            (0.0, mix(main, light, 0.55), 1.0),
            (0.6, main, 1.0),
            (1.0, mix(main, deep, 0.9), 1.0),
        ];
        sheet.circle(
            x,
            y,
            r,
            &Ink::radial((x + r * 0.25, y + r * 0.45), r * 1.5, &body),
        );
        let shine = [(0.0, [1.0; 3], 0.85), (1.0, [1.0; 3], 0.05)];
        let (top, low) = ((x, y - r * 0.92), (x, y - r * 0.05));
        if let Some(path) = curve(
            &[
                (x - r * 0.72, y - r * 0.30),
                (x, y - r * 0.90),
                (x + r * 0.72, y - r * 0.30),
                (x, y - r * 0.12),
            ],
            true,
        ) {
            sheet.fill(&path, &Ink::linear(top, low, &shine));
        }
    }
}

fn orbits(sheet: &mut Sheet, ask: &Ask) {
    let (w, h) = sheet.size();
    let line = ask.color(1);
    sheet.clear(ask.color(0));
    let (cx, cy) = (w * 0.62, h * 0.52);
    let thin = (h / 900.0).max(0.8);
    for i in 1..19 {
        let r = h * 0.062 * i as f32;
        if let Some(path) = tiny_skia::PathBuilder::from_circle(cx, cy, r) {
            let much = if i % 3 == 0 { 0.5 } else { 0.18 };
            sheet.stroke(&path, &Ink::plain(line, much), thin);
        }
    }
    let arcs = [
        (3, 0.3, 2.2, 2),
        (6, 2.4, 1.3, 3),
        (9, 4.0, 1.7, 4),
        (12, 2.7, 0.8, 2),
        (15, 3.3, 0.7, 3),
        (6, 5.2, 0.6, 1),
    ];
    for (i, from, long, color) in arcs {
        let r = h * 0.062 * i as f32;
        let all: Vec<_> = (0..=40)
            .map(|k| {
                let a: f32 = from + long * k as f32 / 40.0;
                (cx + r * a.cos(), cy + r * a.sin())
            })
            .collect();
        if let Some(path) = open(&all) {
            sheet.stroke(&path, &Ink::plain(ask.color(color), 1.0), h * 0.020);
        }
    }
    let balls = [
        (3, 5.3, 0.030, 1),
        (6, 1.1, 0.020, 2),
        (9, 3.3, 0.048, 2),
        (9, 0.4, 0.016, 1),
        (12, 4.9, 0.028, 4),
        (15, 2.5, 0.036, 3),
    ];
    for (i, a, size, color) in balls {
        let (r, a) = (h * 0.062 * i as f32, a as f32);
        sheet.circle(
            cx + r * a.cos(),
            cy + r * a.sin(),
            h * size,
            &Ink::plain(ask.color(color), 1.0),
        );
    }
    sheet.circle(cx, cy, h * 0.055, &Ink::plain(ask.color(2), 1.0));
}

// -- Landscapes ------------------------------------------------------------------

/// A cloud is a heap of balls: where each is, and how large.
struct Cloud {
    middle: (f32, f32),
    size: f32,
    balls: Vec<(f32, f32, f32)>,
}

/// Clouds for a sky that is `wide` times as wide as it is high
fn heaps(wide: f32, seed: u64) -> Vec<Cloud> {
    let mut chance = Chance::new(seed);
    let mut all: Vec<Cloud> = Vec::new();
    for i in 0..26 {
        // Further away, they are smaller, and there are more of them.
        let y = [0.14, 0.30, 0.22, 0.42, 0.36, 0.50, 0.56, 0.46][i % 8] + chance.range(-0.04, 0.04);
        let size = (0.34 - y * 0.50).max(0.05) * chance.range(0.6, 1.15);
        let x = chance.range(-0.05, wide + 0.05);
        let is_free = |c: &Cloud| {
            let (dx, dy) = (c.middle.0 - x, (c.middle.1 - y) * 2.2);
            dx.hypot(dy) > (c.size + size) * 0.85
        };
        if !all.iter().all(is_free) {
            continue;
        }
        let balls = (0..34)
            .map(|_| {
                let dx = chance.range(-1.0, 1.0) * chance.range(0.4, 1.0);
                let high = (1.0 - dx * dx) * 0.42;
                let dy = -chance.one() * high;
                let r = chance.range(0.10, 0.25) * (1.15 - dx.abs() * 0.7);
                (x + dx * size, y + dy * size, r * size)
            })
            .collect();
        all.push(Cloud {
            middle: (x, y),
            size,
            balls,
        });
    }
    all
}

/// Like `rough`, but turned a bit each time, so that nothing runs along the edges
fn wisps(mut x: f32, mut y: f32, count: u32, seed: u32) -> f32 {
    let (mut sum, mut all, mut much) = (0.0, 0.0, 1.0);
    for i in 0..count {
        sum += much * soft(x, y, seed + i);
        all += much;
        much *= 0.55;
        (x, y) = (x * 1.6 - y * 1.2 + 3.1, x * 1.2 + y * 1.6 + 7.7);
    }
    sum / all
}

/// A sky with clouds that are lit from above. `u` and `v` are both in heights of the picture.
fn sky(u: f32, v: f32, colors: (Color, Color, Color), heaps: &[Cloud]) -> Color {
    let (high, low, white) = colors;
    let mut color = mix(high, low, smooth(0.0, 0.75, v));
    // Thin ones, far above
    let thin = wisps(u * 1.3 + v * 0.8, v * 5.0 - u * 0.5, 5, 60);
    color = mix(color, white, smooth(0.52, 0.85, thin) * 0.35);
    let (a, b) = (
        wisps(u * 9.0, v * 9.0, 5, 70) - 0.5,
        wisps(u * 9.0 + 40.0, v * 9.0, 5, 80) - 0.5,
    );
    for cloud in heaps.iter().rev() {
        let (x, y) = (u + a * cloud.size * 0.42, v + b * cloud.size * 0.42);
        let (dx, dy) = (x - cloud.middle.0, y - cloud.middle.1);
        if dx.abs() > cloud.size * 1.4 || dy.abs() > cloud.size * 0.9 {
            continue;
        }
        let (mut much, mut light) = (0.0f32, 0.0);
        for (bx, by, r) in &cloud.balls {
            let (dx, dy) = ((x - bx) / r, (y - by) / r);
            let near = (-(dx * dx + dy * dy) * 1.1).exp();
            much += near;
            light += near * (0.5 - dx * 0.18 - dy * 0.45);
        }
        // They are flat below.
        let flat = smooth(0.16, -0.02, dy / cloud.size);
        let here = smooth(0.24, 0.85, much * flat);
        let up = smooth(0.05, -0.42, dy / cloud.size);
        let light = (light / much.max(0.001) * 0.9 + up * 0.55 + a * 0.3).clamp(0.0, 1.0);
        let shade = mix(mix(mix(low, high, 0.30), white, 0.45), white, light);
        color = mix(color, shade, here * 0.97);
    }
    color
}

fn clouds(sheet: &mut Sheet, ask: &Ask) {
    let h = sheet.height();
    let colors = (ask.color(0), ask.color(1), ask.color(2));
    let all = heaps(sheet.width() / h, 12);
    sheet.shade(|x, y| sky(x / h, y / h * 0.9, colors, &all));
}

fn meadow(sheet: &mut Sheet, ask: &Ask) {
    let (w, h) = sheet.size();
    let white = if ask.is_light {
        [1.0; 3]
    } else {
        hex(0x6b7ea8)
    };
    let colors = (ask.color(0), ask.color(1), white);
    let (grass, deep) = (ask.color(2), ask.color(3));
    let all = heaps(w / h, 5);
    let hill = |u: f32| {
        0.64 - 0.13 * (-(u - 0.68).powi(2) * 5.0).exp() + 0.035 * (u * 5.0 + 1.0).sin() * (1.0 - u)
    };
    let far = |u: f32| 0.60 + 0.035 * (u * 3.1 + 2.2).sin() + 0.008 * (u * 13.0).sin();
    sheet.shade(|x, y| {
        let (u, v) = (x / w, y / h);
        let mut color = match ask.is_light {
            true => sky(x / h, v, colors, &all),
            false => {
                let star = at((x / h * 260.0) as i32, (v * 260.0) as i32, 3);
                let back = sky(x / h, v, colors, &all);
                // Not in front of clouds
                let free = smooth(0.42, 0.34, back[2]) * (0.6 - v).max(0.0);
                add(back, [1.0; 3], smooth(0.9975, 1.0, star) * free)
            }
        };
        let back = far(u);
        let soft_edge = 1.5 / h;
        let haze = mix(
            mix(grass, colors.1, 0.55),
            deep,
            smooth(back, back + 0.12, v) * 0.35,
        );
        color = mix(color, haze, smooth(back - soft_edge, back + soft_edge, v));
        let top = hill(u);
        let t = (v - top) / (1.0 - top);
        let blades = rough(x / h * 90.0, v / (0.25 + t.max(0.0)) * 120.0, 3, 8) - 0.5;
        let patch = rough(u * 5.0 + v * 3.0, v * 9.0, 4, 9) - 0.5;
        // The side away from the sun is darker, and so is where clouds are above.
        let slope = (hill(u + 0.01) - top) * 9.0;
        let shade = smooth(0.0, 1.1, t) * 0.62 + patch * 0.5 + blades * 0.22 - slope;
        let ground = mix(add(grass, [1.0, 1.0, 0.2], 0.10), deep, shade);
        mix(color, ground, smooth(top - soft_edge, top + soft_edge, v))
    });
}

fn ridges(sheet: &mut Sheet, ask: &Ask) {
    let (w, h) = sheet.size();
    let colors = ask.ramp();
    let (sx, sy) = (w * 0.66, h * 0.33);
    sheet.shade(|x, y| {
        let far = (x - sx).hypot(y - sy) / h;
        let color = mix(
            colors[1],
            colors[0],
            smooth(0.9, 0.0, far) * 0.7 + 0.3 * (1.0 - y / h),
        );
        let sun = if ask.is_light {
            hex(0xfffaf0)
        } else {
            hex(0xe8eefc)
        };
        let color = add(color, sun, (-far * 7.0).exp() * 0.25);
        mix(color, sun, smooth(0.062, 0.060, far))
    });
    let count = 8;
    for i in 0..count {
        let t = i as f32 / (count - 1) as f32;
        let base = 0.44 + t * 0.44;
        let high = 0.13 + 0.05 * (1.0 - t);
        let line = move |x: f32| {
            let n = rough(
                x / h * (1.5 + t * 1.4) + i as f32 * 13.0,
                0.5 + i as f32,
                6,
                60,
            );
            base + high - n * high * 2.2
        };
        let near = ramp(&colors[1..], 0.12 + t * 0.88);
        let mist = ramp(&colors[1..], (t - 0.12).max(0.0));
        sheet.change(|x, y, old| {
            let top = line(x) * h;
            if y < top - 1.0 {
                return old;
            }
            let down = (y - top) / h;
            let color = mix(
                near,
                mix(mist, colors[0], 0.25 * (1.0 - t)),
                smooth(0.0, 0.24, down) * 0.75,
            );
            mix(old, color, smooth(top - 0.8, top + 0.8, y))
        });
    }
}

fn dunes(sheet: &mut Sheet, ask: &Ask) {
    let (w, h) = sheet.size();
    let (high, low, sand, dark) = (ask.color(0), ask.color(1), ask.color(2), ask.color(3));
    sheet.shade(|x, y| {
        let star = at((x / h * 300.0) as i32, (y / h * 300.0) as i32, 6);
        let stars = if ask.is_light {
            0.0
        } else {
            smooth(0.9975, 1.0, star) * 0.8
        };
        add(mix(high, low, smooth(0.0, 0.55, y / h)), [1.0; 3], stars)
    });
    // Crests: where each begins and ends, and how high it is. The left side is in the sun, and the right one is not.
    let all = [
        (0.50, 0.055, 0.30, 0.0),
        (0.56, 0.10, 0.75, 1.0),
        (0.66, 0.17, 0.36, 2.0),
        (0.84, 0.26, 0.64, 3.0),
    ];
    for (i, (base, tall, peak, seed)) in all.into_iter().enumerate() {
        let near = i as f32 / 3.0;
        let crest = move |u: f32| {
            let side = if u < peak { 2.0 } else { 1.35 };
            let top = (-((u - peak).abs() * side * (2.6 - near)).powf(1.35)).exp();
            base - tall * top + 0.016 * (u * 7.0 + seed * 2.0).sin()
        };
        sheet.change(|x, y, old| {
            let (u, v) = (x / w, y / h);
            let top = crest(u);
            let inside = smooth(top - 1.0 / h, top + 1.0 / h, v);
            if inside <= 0.0 {
                return old;
            }
            let down = v - top;
            // The edge between light and shadow winds down from the top.
            let edge =
                peak + down * 0.75 + 0.045 * (down * 17.0 + seed).sin() * (down * 6.0).min(1.0);
            let is_dark = smooth(edge - 0.003 - down * 0.02, edge + 0.003 + down * 0.02, u);
            let ripple = (v * 420.0 / (0.6 + near)
                + (u * 34.0 + v * 12.0).sin() * 2.4
                + rough(u * 8.0, v * 8.0, 3, 5) * 9.0)
                .sin();
            let lit = add(
                mix(sand, low, 0.35 * (1.0 - near)),
                [1.0; 3],
                ripple * 0.016 * near - down * 0.25,
            );
            let shade = mix(
                mix(dark, high, 0.30 * (1.0 - near)),
                sand,
                0.16 + down * 0.5,
            );
            mix(old, mix(lit, shade, is_dark), inside)
        });
    }
}

fn northern_lights(sheet: &mut Sheet, ask: &Ask) {
    let (w, h) = sheet.size();
    let (night, green, violet) = (ask.color(0), ask.color(1), ask.color(2));
    sheet.shade(|x, y| {
        let (u, v) = (x / h, y / h);
        let star = at(x as i32 / 2, y as i32 / 2, 2);
        let mut color = mix(night, hex(0x0e2c3f), v);
        color = add(color, [1.0; 3], smooth(0.9985, 1.0, star) * 0.8);
        color = add(color, curtains(u, v, 0.0, green, violet), 1.0);
        let land = 0.90 - 0.10 * rough(u * 2.2, 3.0, 6, 14) - 0.03 * rough(u * 30.0, 1.0, 2, 15);
        mix(
            color,
            scale(night, 0.35),
            smooth(land - 0.001, land + 0.001, v),
        )
    });
    let _ = w;
}

/// The light of an aurora at a place. The saver has the same.
pub fn curtains(u: f32, v: f32, time: f32, green: Color, violet: Color) -> Color {
    let mut all = [0.0; 3];
    for i in 0..3 {
        let t = i as f32;
        let sway = soft(u * 1.3 + t * 7.0 + time * 0.03, time * 0.05 + t, 40 + i) - 0.5;
        let fine = soft(u * 4.0 + time * 0.07, t + time * 0.04, 43) - 0.5;
        let foot = 0.62 - 0.13 * t + sway * 0.50 + fine * 0.08;
        let up = foot - v;
        let ray = 0.35 + 0.65 * soft(u * 26.0 + sway * 30.0, time * 0.25 + t * 5.0, 44 + i);
        let much = match up > 0.0 {
            true => (-up * (4.2 - 0.6 * t)).exp(),
            false => (up * 46.0).exp(),
        };
        let place = soft(u * 0.9 + t * 3.0 - time * 0.02, 2.0 + time * 0.03, 47 + i);
        let much = much * ray * smooth(0.22, 0.75, place) * (0.85 - 0.18 * t);
        all = add(all, mix(green, violet, smooth(0.04, 0.42, up)), much);
    }
    all
}

fn planet(sheet: &mut Sheet, ask: &Ask) {
    let (w, h) = sheet.size();
    let (night, bright, dark) = (ask.color(0), ask.color(1), ask.color(2));
    let (cx, cy, r) = (w * 0.64, h * 0.47, h * 0.235);
    let tilt = -0.38f32;
    let (sin, cos) = tilt.sin_cos();
    sheet.shade(|x, y| {
        let star = at((x / h * 420.0) as i32, (y / h * 420.0) as i32, 8);
        let dust = rough(x / h * 2.0, y / h * 2.0, 5, 9);
        let mut color = add(night, hex(0x40306a), smooth(0.45, 0.9, dust) * 0.55);
        let glint = at((x / h * 420.0) as i32, (y / h * 420.0) as i32, 11);
        color = add(
            color,
            mix([1.0; 3], hex(0xffd0a0), glint),
            smooth(0.9965, 1.0, star) * glint,
        );
        let (dx, dy) = ((x - cx) / r, (y - cy) / r);
        let (a, b) = (dx * cos + dy * sin, -dx * sin + dy * cos);
        // The ring, seen from a bit above
        let flat = b / 0.30;
        let ring = a.hypot(flat);
        let band = smooth(1.28, 1.31, ring) * smooth(2.25, 2.20, ring);
        let gap = 1.0 - 0.9 * smooth(1.80, 1.815, ring) * smooth(1.88, 1.865, ring);
        let band = band * gap * (0.35 + 0.65 * soft(ring * 26.0, 0.0, 12)) * 0.9;
        // The planet throws its shadow on it.
        let in_shadow = smooth(
            0.95,
            1.05,
            (a * 0.9 + flat * 0.35)
                .abs()
                .max(if a > 0.0 { 0.0 } else { 2.0 }),
        );
        let ring_color = scale(mix(bright, [1.0; 3], 0.25), 0.25 + 0.75 * in_shadow);
        let far = dx.hypot(dy);
        let is_behind = flat < 0.0;
        if is_behind {
            color = mix(color, ring_color, band);
        }
        if far < 1.01 {
            let z = (1.0 - far * far).max(0.0).sqrt();
            let lat = b * 0.96 + z * 0.28;
            let lon = a / (1.0 - lat * lat).max(0.02).sqrt();
            let stripe = soft(lat * 9.0 + 0.25 * soft(lon * 3.0, lat * 20.0, 13), 0.3, 14);
            let base = mix(bright, dark, smooth(0.25, 0.8, stripe));
            let light = (-dx * 0.62 - dy * 0.45 + z * 0.64).max(0.0);
            let lit = scale(base, light.powf(0.8) * 1.05 + 0.015);
            color = mix(color, lit, smooth(1.0 + 0.7 / r, 1.0 - 0.7 / r, far));
        }
        if !is_behind {
            color = mix(color, ring_color, band);
        }
        color
    });
}

/// Balls that one sees everything in, on a floor with squares
fn spheres(sheet: &mut Sheet, ask: &Ask) {
    type V = [f32; 3];
    let dot = |a: V, b: V| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let unit = move |a: V| scale(a, 1.0 / dot(a, a).sqrt());
    let (w, h) = sheet.size();
    let colors = [0, 1, 2, 3].map(|i| ask.color(i));
    let red = if ask.is_light {
        hex(0xe23c31)
    } else {
        hex(0x8b1d2c)
    };
    let gold = if ask.is_light {
        hex(0xf1b53a)
    } else {
        hex(0x94701f)
    };
    // Where, how large, which color, and how much like a mirror
    let balls: [(V, f32, Color, f32); 6] = [
        ([0.0, 1.0, 0.0], 1.0, [0.95, 0.96, 1.0], 0.85),
        ([-2.0, 0.62, 0.5], 0.62, red, 0.30),
        ([1.75, 0.55, -0.75], 0.55, gold, 0.38),
        ([0.95, 0.32, -1.85], 0.32, hex(0x2f8fdb), 0.30),
        ([-1.05, 0.28, -1.75], 0.28, [0.9, 0.92, 0.95], 0.8),
        ([3.3, 0.9, 2.3], 0.9, hex(0x35a35a), 0.28),
    ];
    let sun = unit([-0.55, 0.8, -0.5]);
    let hit = move |from: V, to: V| -> Option<(f32, usize)> {
        let mut best: Option<(f32, usize)> = None;
        for (i, (at, r, ..)) in balls.iter().enumerate() {
            let o = [0, 1, 2].map(|k| from[k] - at[k]);
            let b = dot(o, to);
            let d = b * b - dot(o, o) + r * r;
            if d > 0.0 {
                let t = -b - d.sqrt();
                if t > 1e-3 && best.is_none_or(|b| t < b.0) {
                    best = Some((t, i));
                }
            }
        }
        best
    };
    let heaven = move |to: V| {
        let base = mix(colors[1], colors[0], smooth(-0.05, 0.55, to[1]));
        let thick = match to[1] > 0.02 {
            true => {
                smooth(
                    0.50,
                    0.72,
                    wisps(to[0] / to[1] * 0.9 + 4.0, to[2] / to[1] * 0.9, 6, 90),
                ) * smooth(0.02, 0.2, to[1])
            }
            false => 0.0,
        };
        let glare = dot(to, sun).max(0.0).powi(220) * 1.2;
        add(
            mix(base, mix(colors[1], [1.0; 3], 0.6), thick * 0.8),
            [1.0; 3],
            glare,
        )
    };
    let look = move |mut from: V, mut to: V| -> Color {
        let (mut color, mut much) = ([0.0; 3], 1.0);
        for _ in 0..4 {
            let ball = hit(from, to);
            let floor = (to[1] < -1e-4)
                .then(|| -from[1] / to[1])
                .filter(|t| *t > 1e-3);
            let floor = floor.filter(|t| ball.is_none_or(|b| *t < b.0));
            let (t, normal, own, mirror) = match (floor, ball) {
                (Some(t), _) => {
                    let (x, z) = (from[0] + to[0] * t, from[2] + to[2] * t);
                    let is_dark = ((x * 0.9).floor() + (z * 0.9).floor()) as i64 % 2 == 0;
                    (
                        t,
                        [0.0, 1.0, 0.0],
                        if is_dark { colors[3] } else { colors[2] },
                        0.16,
                    )
                }
                (None, Some((t, i))) => {
                    let (at, r, own, mirror) = balls[i];
                    let p = [0, 1, 2].map(|k| (from[k] + to[k] * t - at[k]) / r);
                    (t, p, own, mirror)
                }
                _ => return add(color, heaven(to), much),
            };
            let p = [0, 1, 2].map(|k| from[k] + to[k] * t + normal[k] * 2e-3);
            let is_lit = hit(p, sun).is_none();
            let light = if is_lit {
                dot(normal, sun).max(0.0)
            } else {
                0.0
            };
            // It is a bit darker where balls touch the floor.
            let near = balls
                .iter()
                .map(|(at, r, ..)| ((p[0] - at[0]).hypot(p[2] - at[2]) / r).min(2.0));
            let near = if normal[1] == 1.0 {
                near.fold(2.0, f32::min)
            } else {
                2.0
            };
            let open = 0.45 + 0.55 * smooth(0.0, 1.5, near);
            let mut here = scale(own, 0.32 * open + 0.80 * light);
            let back = scale(normal, 2.0 * dot(to, normal));
            let bounce = [0, 1, 2].map(|k| to[k] - back[k]);
            if is_lit && normal[1] < 1.0 {
                here = add(here, [1.0; 3], dot(bounce, sun).max(0.0).powi(90));
            }
            let fog = 1.0 - (-t * 0.035).exp();
            here = mix(
                here,
                heaven(unit([to[0], to[1].max(0.0) + 0.001, to[2]])),
                fog,
            );
            let rim = (1.0 + dot(to, normal)).clamp(0.0, 1.0).powi(4) * 0.5;
            let mirror = (mirror + rim) * (1.0 - fog);
            color = add(color, here, much * (1.0 - mirror).max(0.0));
            much *= mirror.min(1.0);
            (from, to) = (p, unit(bounce));
        }
        color
    };
    let eye = [-0.9, 1.75, -6.4];
    let ahead = unit([0.11, -0.085, 1.0]);
    let side = unit([ahead[2], 0.0, -ahead[0]]);
    let up = [
        ahead[1] * side[2] - ahead[2] * side[1],
        ahead[2] * side[0] - ahead[0] * side[2],
        ahead[0] * side[1] - ahead[1] * side[0],
    ];
    sheet.shade(|x, y| {
        let mut all = [0.0; 3];
        for (dx, dy) in [
            (-0.25, -0.125),
            (0.125, -0.25),
            (0.25, 0.125),
            (-0.125, 0.25),
        ] {
            let (a, b) = ((x + dx - w / 2.0) / h * 1.05, (h / 2.0 - y - dy) / h * 1.05);
            let to = [0, 1, 2].map(|k| ahead[k] * 1.45 + side[k] * a + up[k] * b);
            all = add(all, look(eye, unit(to)).map(|c| c.min(1.0)), 0.25);
        }
        all
    });
}
