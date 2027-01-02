//! Screens of a place that has an alarm more often than it should, as they were drawn for animated films before there were computers
//! that could: flat lines in orange and mint green on black, with letters squeezed into their boxes. All places are our own.

use std::f32::consts::{PI, TAU};

use tiny_skia::{Path, Transform};

use super::{Ask, Group, Wall};
use crate::draw::{Color, Ink, Sheet, mix, polygon, rounded, scale, smooth};
use crate::noise::at;
use crate::text::{self, Font};

/// Black, orange, mint green, olive, red and white
const COLORS: &[u32] = &[0x050403, 0xff8c1a, 0x46d99a, 0x77804a, 0xb0281a, 0xf4ece0];

const fn alarm(
    id: &'static str,
    label: &'static str,
    themes: &'static [&'static str],
    draw: fn(&mut Sheet, &Ask),
) -> Wall {
    Wall {
        id,
        label,
        group: Group::Scene,
        themes,
        light: COLORS,
        dark: &[],
        draw,
    }
}

pub static ALL: &[Wall] = &[
    alarm(
        "outer-perimeter",
        // Translators: The border around a place that is defended
        tr_later!("Outer Perimeter"),
        &["code-amber"],
        perimeter,
    ),
    alarm(
        "relay-net",
        // Translators: A net of stations that pass on signals
        tr_later!("Relay Net"),
        &["code-amber"],
        net,
    ),
];

/// A line that shines a bit
fn stroke(sheet: &mut Sheet, path: &Path, color: Color, wide: f32) {
    sheet.stroke(path, &Ink::plain(color, 0.07).lit(), wide * 4.5);
    sheet.stroke(path, &Ink::plain(color, 0.10).lit(), wide * 2.4);
    sheet.stroke(path, &Ink::plain(color, 1.0), wide);
}

/// Letters that are made as wide and as high as their place is, whatever that does to them
fn fit(sheet: &mut Sheet, text: &str, (x, y, w, h): (f32, f32, f32, f32), color: Color) {
    let Some(path) = text::line(text, Font::Narrow).0 else {
        return;
    };
    let b = path.bounds();
    let (sx, sy) = (w / b.width().max(0.01), h / b.height().max(0.01));
    let to = Transform::from_row(sx, 0.0, 0.0, sy, x - b.left() * sx, y - b.top() * sy);
    sheet.place(&path, &Ink::plain(color, 1.0), to);
}

/// A box with a large line and a small one, between two thick bars
fn sign(sheet: &mut Sheet, (x, y): (f32, f32), u: f32, (large, small): (&str, &str), color: Color) {
    let (w, h) = (318.0 * u, 96.0 * u);
    for left in [x, x + w - 13.0 * u] {
        if let Some(bar) = rounded(left, y - 5.0 * u, 13.0 * u, h + 10.0 * u, 6.5 * u) {
            sheet.fill(&bar, &Ink::plain(color, 1.0));
        }
    }
    let (x, w) = (x + 24.0 * u, w - 48.0 * u);
    if let Some(edge) = rounded(x, y, w, h, 7.0 * u) {
        sheet.fill(&edge, &Ink::plain([0.02, 0.016, 0.012], 1.0));
        stroke(sheet, &edge, color, 3.5 * u);
    }
    fit(
        sheet,
        large,
        (x + 10.0 * u, y + 11.0 * u, w - 20.0 * u, 42.0 * u),
        color,
    );
    sheet.rect(x, y + 61.0 * u, w, 3.0 * u, &Ink::plain(color, 1.0));
    fit(
        sheet,
        small,
        (x + w * 0.34, y + 71.0 * u, w * 0.66 - 12.0 * u, 15.0 * u),
        color,
    );
}

/// How far a place in a cell is from the strokes of a sign that nobody can read, if the cell is 1 by 1
fn rune(x: f32, y: f32, bits: f32) -> f32 {
    let bits = (bits * 128.0) as u32 | 0b100_0001;
    let line = |x0: f32, y0: f32, x1: f32, y1: f32| {
        let (dx, dy) = (x1 - x0, y1 - y0);
        let t = (((x - x0) * dx + (y - y0) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
        (x - x0 - dx * t).hypot(y - y0 - dy * t)
    };
    let (l, r, t, m, b) = (0.2, 0.8, 0.14, 0.5, 0.86);
    let all = [
        line(l, t, r, t),
        line(l, t, l, m),
        line(r, t, r, m),
        line(l, m, r, m),
        line(l, m, l, b),
        line(r, m, r, b),
        line(l, b, r, b),
    ];
    let seen = all.iter().enumerate().filter(|(i, _)| bits & (1 << i) != 0);
    seen.map(|(_, d)| *d).fold(1.0, f32::min)
}

fn perimeter(sheet: &mut Sheet, ask: &Ask) {
    let (w, h) = sheet.size();
    let u = (h / 800.0).min(w / 1100.0);
    let (cx, cy) = (w / 2.0, h / 2.0);
    let [black, orange, mint, olive, red] = [0, 1, 2, 3, 4].map(|i| ask.color(i));
    // All in units
    const INNER: f32 = 196.0;
    const OUTER: f32 = 350.0;
    const ROAD: f32 = 66.0;
    let soft = 0.6 / u;
    sheet.shade(|px, py| {
        let (x, y) = ((px + 0.5 - cx) / u, (py + 0.5 - cy) / u);
        let r = x.hypot(y);
        let turn = y.atan2(x);
        let low = smooth(-0.1, 1.0, y / 420.0);
        // Above it is green, and below red.
        let ring_color = mix(
            mix(olive, mint, smooth(0.0, 1.0, -y / 360.0) * 0.5),
            red,
            low * 0.85,
        );
        let code_color = mix(mint, red, smooth(0.62, 1.0, y / 420.0) * 0.8);
        let lit = |far: f32, wide: f32, color: Color| {
            let line = smooth(wide + soft, wide - soft, far);
            let air = 0.16 * (-(far - wide).max(0.0) / 5.0).exp();
            scale(color, line.max(air))
        };
        let mut sum = black;
        let mut add = |c: Color| sum = [0, 1, 2].map(|k: usize| sum[k].max(c[k]));
        if r > INNER - 12.0 && r < OUTER - 10.0 {
            let n = ((r - INNER) / 20.0).round().max(0.0);
            let far = (r - INNER - n * 20.0).abs();
            // Each has gaps, with steps to the next one.
            let gap = at(n as i32, 3, 71) * TAU;
            let away = ((turn - gap + PI).rem_euclid(TAU) - PI).abs() * r;
            if away > 16.0 {
                add(lit(far, 1.7, ring_color));
            }
            if r < INNER + n.max(1.0) * 20.0 + 20.0 && (away - 18.0).abs() < 8.0 && n < 7.0 {
                let between = r > INNER + n * 20.0 - 1.0 && r < INNER + n * 20.0 + 11.0;
                if between {
                    add(lit((away - 18.0).abs(), 1.7, ring_color));
                }
            }
        }
        if r >= OUTER - 10.0 {
            if y.abs() > ROAD + 8.0 {
                // Lines and signs take turns, all along rings.
                let pitch = 46.0;
                let n = ((r - OUTER) / pitch).floor();
                let inside = r - OUTER - n * pitch;
                add(lit(
                    (inside - 2.0).abs(),
                    1.6,
                    scale(mix(olive, code_color, 0.55), 0.8),
                ));
                let (high, wide) = (28.0, 21.0);
                if n >= 0.0 && (11.0..11.0 + high).contains(&inside) {
                    let middle = OUTER + n * pitch + 25.0;
                    let count = (TAU * middle / wide).floor();
                    let cell = (turn + PI) / TAU * count;
                    let (i, s) = (cell.floor(), cell.fract());
                    let bits = at(i as i32, n as i32, 72);
                    // Some are missing, as words end.
                    if at(i as i32 / 5, n as i32, 73) > 0.16 {
                        let far = rune(s, (inside - 11.0) / high, bits) * 22.0;
                        let dim = 0.62 + 0.38 * at(i as i32 / 9, n as i32, 74);
                        add(lit(far, 2.3, scale(code_color, dim)));
                    }
                }
            } else {
                let far = (y.abs() - 22.0 * (y.abs() / 22.0).round()).abs();
                let stop = (x.abs() - OUTER - 30.0 * (y.abs() / 22.0).round()).max(0.0);
                if stop > 0.0 {
                    add(lit(far, 1.6, scale(mint, 0.62)));
                }
            }
        }
        sum
    });

    // Three stations
    let cells = [
        (-PI / 2.0, "STATION 01", "NORTH"),
        (PI / 6.0, "STATION 02", "EAST"),
        (PI * 5.0 / 6.0, "STATION 03", "WEST"),
    ];
    let size = 88.0 * u;
    for (angle, name, side) in cells {
        let (x, y) = (cx + angle.cos() * size * 1.0, cy + angle.sin() * size * 1.0);
        let corner = |k: usize| {
            let a = k as f32 * PI / 3.0 + PI / 6.0;
            (x + a.cos() * size, y + a.sin() * size)
        };
        let all: Vec<_> = (0..6).map(corner).collect();
        let Some(path) = polygon(&all) else {
            continue;
        };
        sheet.fill(&path, &Ink::plain(black, 1.0));
        stroke(sheet, &path, orange, 3.0 * u);
        let wide = size * 1.24;
        fit(
            sheet,
            name,
            (x - wide / 2.0, y - 30.0 * u, wide, 26.0 * u),
            orange,
        );
        sheet.rect(
            x - size * 0.86,
            y + 2.0 * u,
            size * 1.72,
            2.5 * u,
            &Ink::plain(orange, 1.0),
        );
        fit(
            sheet,
            side,
            (x - wide * 0.28, y + 12.0 * u, wide * 0.56, 17.0 * u),
            orange,
        );
    }

    let (left, right) = (30.0 * u, w - 348.0 * u);
    let (top, bottom) = (40.0 * u, h - 190.0 * u);
    sign(
        sheet,
        (left, top),
        u,
        ("TYPE-C OUTER PERIMETER", "ON RELAY 03"),
        orange,
    );
    sign(
        sheet,
        (right, top),
        u,
        ("004,512 SEC.", "UNTIL CONTACT"),
        orange,
    );
    sign(
        sheet,
        (left, bottom),
        u,
        ("SEAL NO. 208", "ON RELAY 03"),
        orange,
    );
    sign(
        sheet,
        (right, bottom),
        u,
        ("000,041 SEC.", "SINCE THE ALARM"),
        orange,
    );
}

/// A plane of hexagons as seen from above it, with another one far below
fn net(sheet: &mut Sheet, ask: &Ask) {
    let (w, h) = sheet.size();
    let [black, orange, mint, _, red, white] = [0, 1, 2, 3, 4, 5].map(|i| ask.color(i));
    sheet.clear(black);
    let u = (h / 800.0).max(0.05);
    // Places of a plane that is `down` below the eye
    let to = |x: f32, z: f32, down: f32| {
        let t = 560.0 * u / z;
        (w * 0.5 + x * t, h * 0.24 + down * t)
    };
    let corner = |i: i32, j: i32, k: i32, size: f32| {
        let a = k as f32 * PI / 3.0;
        let (x, z) = (
            i as f32 * 1.5 * size,
            (j as f32 + (i & 1) as f32 * 0.5) * 3f32.sqrt() * size,
        );
        (x + a.cos() * size, z + a.sin() * size)
    };
    for (down, size, color, wide, most) in [
        (3.1, 0.52, mix(black, [0.42, 0.56, 0.66], 0.50), 1.5, 26),
        (1.45, 1.05, mint, 4.2, 11),
    ] {
        for j in (0..most).rev() {
            for i in -most * 2..=most * 2 {
                for k in 0..3 {
                    let (a, b) = (corner(i, j, k, size), corner(i, j, k + 1, size));
                    let (za, zb) = (a.1 + 1.0, b.1 + 1.0);
                    if za.min(zb) < 0.6 {
                        continue;
                    }
                    let (p, q) = (to(a.0, za, down), to(b.0, zb, down));
                    if p.0.max(q.0) < -50.0 || p.0.min(q.0) > w + 50.0 {
                        continue;
                    }
                    // Far away, they are thin and dark.
                    let near = (3.0 / za).clamp(0.14, 1.0);
                    let wide = (wide * near * u).max(0.5);
                    let color = mix(black, color, (0.25 + near).min(1.0));
                    sheet.line(p, q, wide * 4.0, &Ink::plain(color, 0.07).lit());
                    sheet.line(p, q, wide, &Ink::plain(color, 1.0));
                }
            }
        }
    }
    // Stations at some of the corners
    for (n, (i, j)) in [
        (-2, 2),
        (0, 3),
        (1, 1),
        (-1, 1),
        (3, 3),
        (-4, 4),
        (2, 5),
        (4, 2),
        (-3, 1),
        (0, 6),
        (-6, 6),
        (6, 5),
    ]
    .into_iter()
    .enumerate()
    {
        let (x, z) = corner(i, j, 0, 1.05);
        let (x, y) = to(x, z + 1.0, 1.45);
        let size = (26.0 * u * 3.0 / (z + 1.0)).clamp(5.0 * u, 26.0 * u);
        let is_cut = n % 4 == 3;
        let color = if is_cut { red } else { orange };
        if let Some(ring) = rounded(
            x - size,
            y - size * 0.45,
            size * 2.0,
            size * 0.9,
            size * 0.45,
        ) {
            stroke(sheet, &ring, color, 3.2 * u * (size / (26.0 * u)).max(0.5));
        }
        let (name, high) = (format!("{}", 142 + n * 97), size * 0.9);
        fit(
            sheet,
            &name,
            (x - size * 0.7, y - size * 0.7 - high, size * 1.4, high),
            color,
        );
        if is_cut {
            let (x, y) = (x + size * 1.5, y - size * 0.45);
            sheet.rect(x, y, size * 2.6, size * 0.95, &Ink::plain(red, 1.0));
            let inside = (x + size * 0.25, y + size * 0.2, size * 2.1, size * 0.55);
            fit(sheet, "BREAK", inside, black);
        }
    }
    // One that has come off
    let (x, y, size) = (w * 0.52, h * 0.17, 330.0 * u);
    let lost: Vec<_> = (0..6)
        .map(|k| k as f32 * PI / 3.0 + 0.24)
        .map(|a| (x + a.cos() * size, y + a.sin() * size * 0.34))
        .collect();
    if let Some(path) = polygon(&lost) {
        stroke(sheet, &path, white, 4.5 * u);
    }
    let (left, right) = (30.0 * u, w - 348.0 * u);
    sign(
        sheet,
        (left, 40.0 * u),
        u,
        ("RELAY STATUS", "SECOND NET"),
        orange,
    );
    sign(
        sheet,
        (right, 40.0 * u),
        u,
        ("081 EAST LINK", "DISCONNECTED"),
        orange,
    );
    sign(
        sheet,
        (left, h - 190.0 * u),
        u,
        ("014 WEST LINK", "SUSPENDED"),
        orange,
    );
    sign(
        sheet,
        (right, h - 190.0 * u),
        u,
        ("082 EAST LINK", "TIMED OUT"),
        orange,
    );
}
