//! Rain on a window above a street at night: the other look of Rainy Window

use std::f32::consts::TAU;

use super::calm::blur;
use super::{Ask, Now, Saver};
use crate::draw::{Color, Sheet, add, hex, mix, rows, scale, smooth};
use crate::noise::{Chance, at, soft};

struct Drop {
    at: (f32, f32),
    r: f32,
    speed: f32,
    /// How fast it would like to be
    goal: f32,
    /// Since it last left a small one behind
    gone: f32,
}

pub struct Street {
    /// Outside, as it is seen through the wet glass, and through a drop
    fog: Vec<Color>,
    clear: Vec<Color>,
    wide: usize,
    /// How thick the water is at each pixel, which is how high a drop is there
    water: Vec<f32>,
    /// Where the fog was wiped away, from 0 to 1
    wiped: Vec<f32>,
    drops: Vec<Drop>,
    left: f32,
    chance: Chance,
    /// How many drops come, how large they are, and how thick the fog is
    rain: f32,
    size: f32,
    thick: f32,
    due: f32,
}

impl Street {
    pub fn new(ask: &Ask) -> Self {
        let wall = ask.wall();
        let wide = ask.size.0 as usize;
        let h = ask.high();
        // Outside, it gets dark, and there are lights.
        let mut chance = Chance::new(ask.seed);
        let mut all: Vec<Color> = wall
            .data()
            .chunks(4)
            .enumerate()
            .map(|(i, p)| {
                let c = [0, 1, 2].map(|i| (f32::from(p[i]) / 255.0).powi(2));
                let gray = (c[0] + c[1] + c[2]) / 3.0;
                scale(mix(c, [gray * 0.8, gray * 0.95, gray * 1.2], 0.45), {
                    // Brightest above the houses, and dark further up and on the street
                    let v = (i / wide) as f32 / h;
                    0.12 + 0.30 * (-((v - 0.45) * 2.6).powi(2)).exp()
                })
            })
            .collect();
        for _ in 0..(ask.wide() / h * 24.0) as usize {
            let color = *chance.pick(&[
                hex(0xffb050),
                hex(0xffd9a0),
                hex(0xff5a3c),
                hex(0x7fd0ff),
                hex(0xffe9c8),
                hex(0x60ffb0),
            ]);
            let (x, y) = (chance.one() * wide as f32, h * chance.range(0.30, 0.86));
            let r = h * chance.range(0.012, 0.034);
            let bright = chance.range(0.5, 1.6);
            for py in (y - r).max(0.0) as usize..((y + r) as usize + 1).min(h as usize) {
                for px in (x - r).max(0.0) as usize..((x + r) as usize + 1).min(wide) {
                    let far = (px as f32 - x).hypot(py as f32 - y) / r;
                    let i = py * wide + px;
                    // Lights that are out of focus are disks, a bit brighter at their edge.
                    let much = smooth(1.0, 0.90, far) * (0.7 + 0.3 * far) * bright;
                    all[i] = [0, 1, 2].map(|k| all[i][k] + color[k] * much);
                }
            }
        }
        let clear = blur(&all, wide, (h / 260.0) as usize + 1);
        let fog = blur(&all, wide, (h / 28.0) as usize + 1);
        let mut window = Self {
            fog,
            clear,
            wide,
            water: vec![0.0; all.len()],
            wiped: vec![0.0; all.len()],
            drops: Vec::new(),
            left: 0.0,
            chance,
            rain: ask.number("rain"),
            size: ask.number("size"),
            thick: ask.number("fog"),
            due: 0.0,
        };
        for _ in 0..(ask.wide() / h * 420.0 * window.rain) as usize {
            window.fall(h);
        }
        window
    }

    /// One more drop hits the glass.
    fn fall(&mut self, h: f32) {
        let c = &mut self.chance;
        let high = self.water.len() / self.wide;
        let r = h * self.size * (0.0022 + 0.0155 * c.one().powi(5));
        let (x, y) = (c.one() * self.wide as f32, c.one() * high as f32);
        if r > h * self.size * 0.0085
            && self.drops.len() < (16.0 * self.rain * self.wide as f32 / h) as usize
        {
            self.drops.push(Drop {
                at: (x, y),
                r,
                speed: 0.0,
                goal: 0.0,
                gone: 0.0,
            });
        }
        self.spot(x, y, r, 1.0);
    }

    /// Water in the shape of a drop, `long` times as high as it is wide
    fn spot(&mut self, x: f32, y: f32, r: f32, long: f32) {
        let high = self.water.len() / self.wide;
        let r = r.max(1.0);
        // None is exactly round.
        let odd = at(x as i32, y as i32, 9) * TAU;
        let reach = r * 1.25;
        let side = |v: f32, max: usize| (v.max(0.0) as usize).min(max);
        for py in side(y - reach * long, high)..side(y + reach + 1.0, high) {
            for px in side(x - reach, self.wide)..side(x + reach + 1.0, self.wide) {
                let (dx, dy) = ((px as f32 + 0.5 - x) / r, (py as f32 + 0.5 - y) / r);
                // Longer, and thinner, above
                let (dx, dy) = match dy < 0.0 {
                    true => (dx * (1.0 - 0.35 * dy / long * (long - 1.0)), dy / long),
                    false => (dx, dy),
                };
                let angle = dy.atan2(dx);
                let edge =
                    1.0 + 0.10 * (angle * 2.0 + odd).sin() + 0.06 * (angle * 3.0 - odd).sin();
                let far = dx.hypot(dy) / edge;
                if far < 1.0 {
                    let i = py * self.wide + px;
                    let thick = (1.0 - far * far).sqrt() * r;
                    self.water[i] = self.water[i].max(thick);
                }
            }
        }
    }

    fn go(&mut self, step: f32, h: f32) {
        self.due += step * 70.0 * self.rain * self.wide as f32 / h;
        while self.due > 1.0 {
            self.due -= 1.0;
            self.fall(h);
        }
        // Small ones dry up, and the fog comes back.
        let wide = self.wide;
        rows(&mut self.water, wide, |_, row| {
            row.iter_mut()
                .for_each(|w| *w = (*w - h * step * 0.00022).max(0.0));
        });
        rows(&mut self.wiped, wide, |_, row| {
            row.iter_mut()
                .for_each(|w| *w = (*w - step * 0.10).max(0.0));
        });
        let mut drops = std::mem::take(&mut self.drops);
        for drop in &mut drops {
            // They wait, run, and wait again. Heavy ones don't wait for long.
            let heavy = drop.r / (h * self.size * 0.012);
            if self.chance.is((step * 0.9).min(1.0)) {
                drop.goal = self.chance.range(-0.20, 0.42).max(0.0) * h * heavy;
            }
            drop.speed += (drop.goal - drop.speed) * (step * 5.0).min(1.0);
            if drop.speed < h * 0.006 {
                self.spot(drop.at.0, drop.at.1, drop.r, 1.0);
                continue;
            }
            let before = drop.at;
            drop.at.1 += drop.speed * step;
            let aside = soft(drop.at.1 / h * 17.0, before.0 / h * 3.0, 7) - 0.5;
            drop.at.0 += aside * (drop.at.1 - before.1) * 1.3;
            let (x, y) = drop.at;
            // What it runs over gets dry, and one can see through there.
            let high = self.water.len() / wide;
            let side = |v: f32, max: usize| (v.max(0.0) as usize).min(max);
            let (left, right) = (side(x - drop.r * 0.95, wide), side(x + drop.r * 0.95, wide));
            for py in side(before.1 - drop.r * 2.6, high)..side(y, high) {
                self.water[py * wide + left..py * wide + right].fill(0.0);
                for px in left..right {
                    let far = ((px as f32 + 0.5 - x) / (drop.r * 0.95)).abs();
                    let i = py * wide + px;
                    self.wiped[i] = self.wiped[i].max(smooth(1.0, 0.55, far));
                }
            }
            drop.gone += y - before.1;
            if drop.gone > drop.r * self.chance.range(2.4, 9.0) {
                drop.gone = 0.0;
                let small = drop.r * self.chance.range(0.14, 0.38);
                let at = x + self.chance.range(-0.35, 0.35) * drop.r;
                self.spot(at, before.1 - drop.r * 2.9, small, 1.0);
                // It gets smaller that way.
                drop.r *= 0.992;
            }
            let long = 1.0 + (drop.speed / h * 4.5).min(1.1);
            self.spot(x, y, drop.r, long);
        }
        drops.retain(|d| d.at.1 < h * 1.06);
        self.drops = drops;
    }
}

impl Saver for Street {
    fn draw(&mut self, sheet: &mut Sheet, now: &Now) {
        let (_, h) = sheet.size();
        self.left = (self.left + now.step).min(0.1);
        const STEP: f32 = 1.0 / 60.0;
        while self.left > 0.0 {
            self.left -= STEP;
            self.go(STEP, h);
        }
        let (water, wiped, wide) = (&self.water, &self.wiped, self.wide);
        let (fog, clear) = (&self.fog, &self.clear);
        let high = water.len() / wide;
        let thick_fog = (0.80 * self.thick).min(1.0);
        sheet.shade(|x, y| {
            let (px, py) = (x as usize, y as usize);
            let i = py * wide + px;
            let gray = add(scale(fog[i], 0.85), hex(0x8fa3bd), 0.030 * thick_fog);
            let behind = mix(clear[i], gray, thick_fog * (1.0 - wiped[i] * 0.85));
            // Light is stronger than what a screen shows.
            let shown = |c: Color| c.map(|c| 1.0 - (-c.max(0.0).powf(0.72) * 2.1).exp());
            let thick = water[i];
            if thick <= 0.0 {
                return shown(behind);
            }
            let get = |x: usize, y: usize| water[y.min(high - 1) * wide + x.min(wide - 1)];
            let slope_x = (get(px + 1, py) - get(px.saturating_sub(1), py)) * 0.5;
            let slope_y = (get(px, py + 1) - get(px, py.saturating_sub(1))) * 0.5;
            // How much it points to a side, from -1 to 1
            let long = (1.0 + slope_x * slope_x + slope_y * slope_y).sqrt();
            let (sx, sy) = (slope_x / long, slope_y / long);
            // A drop is a small lens that shows a lot of what is outside, upside down.
            let of = |v: f32, max: usize| (v.max(0.0) as usize).min(max - 1);
            let from_x = of(x + sx * h * 0.30, wide);
            let from_y = of(y + sy * h * 0.42, high);
            let inside = clear[from_y * wide + from_x];
            // Its rim is dark, as the light there comes from the sides. Below, it is that of the sky.
            let flat = (1.0 - sx * sx - sy * sy).max(0.0).sqrt();
            let rim = smooth(0.0, 0.62, flat);
            let sky = smooth(0.15, 0.9, -sy) * 0.16;
            let light = add(
                scale(inside, 1.35 * (0.22 + 0.78 * rim)),
                hex(0xcfe2ff),
                sky,
            );
            let spot = smooth(0.30, 0.0, (sx - 0.42).hypot(sy - 0.52));
            let light = add(light, [1.0; 3], spot * spot * 0.9);
            mix(shown(behind), shown(light), smooth(0.0, 1.2, thick))
        });
    }
}
